//! Direct, position-independent Linux x86-64 code generation for development builds.
mod division;
mod elf;
mod fragment;
mod ranges;
mod records;
mod vector;

pub(crate) use fragment::Fragment;

mod rt {
    include!(concat!(env!("OUT_DIR"), "/symbols.rs"));
    pub const CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime.bin"));
}

use crate::{Diagnostic, Program, ir::*};

impl Program {
    pub fn emit_elf(&self) -> Result<Vec<u8>, Diagnostic> {
        self.link_input().link(&[])
    }
}

impl LinkInput<'_> {
    pub(crate) fn link(self, modules: &[(Group, Fragment)]) -> Result<Vec<u8>, Diagnostic> {
        self.require_xeno_abi()?;
        let function = &self.functions[self.entry()?];
        let mut code = Emitter {
            program: self,
            frame_size: 0,
            peak: 0,
            bytes: vec![0; elf::PREFIX],
            function,
            calls: Vec::new(),
            relocations: None,
            literals: Vec::new(),
            returns: Vec::new(),
            ranges: ranges::Ranges::default(),
            cursor: None,
        };
        code.bytes.extend_from_slice(rt::CODE);
        let entry = code.bytes.len();
        code.runtime(rt::HOST_ENTER);
        code.call(self.entry()?, &[])?;
        if function.ret == Ty::I64 {
            code.print_number(true, function.pos);
        }
        code.bytes
            .extend([0x31, 0xff, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]); // exit(0)
        let mut starts = Vec::with_capacity(self.functions.len());
        for (group, fragment) in modules {
            code.functions(
                &self.functions[starts.len()..group.range.start],
                &mut starts,
            )?;
            fragment.emit(&mut code, self.functions, &mut starts, group)?;
        }
        code.functions(&self.functions[starts.len()..], &mut starts)?;
        for (site, id) in std::mem::take(&mut code.calls) {
            code.patch(site, starts[id]);
        }
        for (site, text) in std::mem::take(&mut code.literals) {
            code.patch(site, code.bytes.len());
            code.bytes.extend((text.len() as u64).to_le_bytes());
            code.bytes.extend_from_slice(text.as_bytes());
        }
        elf::finish(code.bytes, entry)
    }
}

struct Emitter<'a> {
    program: LinkInput<'a>,
    frame_size: u32,
    peak: u32,
    function: &'a Function,
    calls: Vec<(usize, usize)>,
    literals: Vec<(usize, std::sync::Arc<str>)>,
    returns: Vec<usize>,
    ranges: ranges::Ranges,
    cursor: Option<usize>,
    bytes: Vec<u8>,
    relocations: Option<fragment::Relocations>,
}

// These registers are untouched by the runtime. Preserve them across Xeno calls.
const SAVED: [u8; 4] = [13, 14, 15, 3]; // r13, r14, r15, rbx

fn local_register(f: &Function, id: usize) -> Option<u8> {
    // Later declarations tend to include the innermost loop's temporaries.
    let index = f.locals.len().checked_sub(id + 1)?;
    let &reg = SAVED.get(index)?;
    let ty = f.locals[id].ty;
    (id >= f.params && (ty.is_integer() || ty == Ty::Bool)).then_some(reg)
}

// The low four bits select the same condition for Jcc and SETcc.
fn comparison(op: Op, ty: Ty) -> Option<u8> {
    use Op::*;
    Some(match op {
        Eq => 4,
        Ne => 5,
        Lt if !ty.signed() => 2,
        Le if !ty.signed() => 6,
        Gt if !ty.signed() => 7,
        Ge if !ty.signed() => 3,
        Lt => 12,
        Le => 14,
        Gt => 15,
        Ge => 13,
        _ => return None,
    })
}

impl<'a> Emitter<'a> {
    fn functions(
        &mut self,
        functions: &'a [Function],
        starts: &mut Vec<usize>,
    ) -> Result<(), Diagnostic> {
        for function in functions {
            starts.push(self.bytes.len());
            self.function = function;
            self.emit_function()?;
        }
        Ok(())
    }

    fn branch(&mut self, opcode: &[u8]) -> usize {
        self.bytes.extend_from_slice(opcode);
        let site = self.bytes.len();
        self.bytes.extend([0; 4]);
        site
    }

    fn patch(&mut self, site: usize, target: usize) {
        let delta = target as i64 - (site + 4) as i64;
        self.bytes[site..site + 4].copy_from_slice(&(delta as i32).to_le_bytes());
    }

    fn runtime(&mut self, offset: usize) {
        let site = self.branch(&[0xe8]);
        self.runtime_at(site, offset);
    }

    fn runtime_at(&mut self, site: usize, offset: usize) {
        if let Some(relocations) = &mut self.relocations {
            relocations.runtime.push(site);
        }
        self.patch(site, elf::PREFIX + offset);
    }

    fn source_position(&mut self, pos: usize) {
        if let Some(relocations) = &mut self.relocations {
            relocations.positions.push(self.bytes.len());
        }
        self.bytes.extend((pos as u32).to_le_bytes());
    }

    fn io(&mut self, handler: usize, pos: usize) {
        self.bytes.extend([0x41, 0xba]); // mov r10d, source offset
        self.source_position(pos);
        self.runtime(handler);
    }

    fn print_number(&mut self, newline: bool, pos: usize) {
        self.bytes.extend([0x48, 0x89, 0xc7]); // mov rdi, rax
        self.bytes.extend([0xbe, newline as u8, 0, 0, 0]);
        self.bytes.extend([0xba, 1, 0, 0, 0]);
        self.io(rt::PRINT_I64, pos);
    }

    fn trap(&mut self, condition: u8, pos: usize, handler: usize) {
        // mov preserves the flags from the operation being checked.
        self.bytes.push(0xbf);
        self.source_position(pos);
        let site = self.branch(&[0x0f, condition]);
        self.runtime_at(site, handler);
    }

    fn false_branch(&mut self, expr: &Expr) -> Result<u8, Diagnostic> {
        if let Kind::Binary(op, left, right) = &expr.kind
            && let Some(cc) = comparison(*op, left.ty)
        {
            if let Kind::Local(id) = left.kind
                && let Some(reg) = local_register(self.function, id)
                && let Kind::Int(n) = right.kind
                && let Ok(bound) = i32::try_from(n)
            {
                self.signed_immediate(0x81, 0xf8, reg, bound); // cmp reg, imm
            } else if matches!(right.kind, Kind::Int(0) | Kind::Bool(false)) {
                self.expr(left)?;
                self.bytes.extend([0x48, 0x85, 0xc0]); // test rax, rax
            } else {
                self.operands(left, right)?;
                self.bytes.extend([0x48, 0x39, 0xc8]); // cmp rax, rcx
            }
            return Ok(0x80 | (cc ^ 1));
        }
        self.expr(expr)?;
        self.bytes.extend([0x48, 0x85, 0xc0]);
        Ok(0x84)
    }

    fn test(&mut self, expr: &Expr) -> Result<usize, Diagnostic> {
        let mark = self.frame_size;
        let branch = self.false_branch(expr)?;
        self.frame_size = mark;
        Ok(self.branch(&[0x0f, branch]))
    }

    fn call(&mut self, id: usize, args: &[Expr]) -> Result<(), Diagnostic> {
        let mut slots = args.len();
        if let Some(size) = self.program.aggregate_size(self.program.functions[id].ret) {
            // The first push is the address of caller-owned return storage.
            let target = self.storage(size)?;
            self.address(target);
            self.bytes.push(0x50);
            slots += 1;
        }
        for (i, arg) in args.iter().enumerate() {
            self.expr(arg)?;
            if arg.snapshot_argument(&args[i + 1..]) {
                self.snapshot(arg.ty)?;
            }
            self.bytes.push(0x50);
        }
        let site = self.branch(&[0xe8]);
        self.calls.push((site, id));
        if slots > 0 {
            self.bytes.extend([0x48, 0x81, 0xc4]); // add rsp, argument bytes
            self.bytes.extend(((slots * 8) as u32).to_le_bytes());
        }
        Ok(())
    }

    // The caller pushes arguments left-to-right. Owned locals and the result sit below rbp.
    fn slot(&mut self, opcode: u8, id: usize) {
        self.frame(opcode, id, 0);
    }

    fn borrow(&mut self, id: usize, reg: u8) {
        let owner = self.function.locals[id].ty.is_owner();
        self.frame(if owner { 0x8d } else { 0x8b }, id, reg);
    }

    fn frame(&mut self, opcode: u8, id: usize, reg: u8) {
        if let Some(local) = local_register(self.function, id) {
            debug_assert!(opcode != 0x8d, "scalar locals have no exposed addresses");
            self.bytes
                .extend([0x48 | local >> 3, opcode, 0xc0 | reg << 3 | (local & 7)]);
            return;
        }
        let params = self.function.params as i32;
        let distance = params - id as i32;
        let offset = if distance > 0 {
            distance + 1
        } else {
            distance - 1
        };
        let displacement = offset * 8;
        if let Ok(short) = i8::try_from(displacement) {
            self.bytes
                .extend([0x48, opcode, 0x45 | reg << 3, short as u8]);
        } else {
            self.bytes.extend([0x48, opcode, 0x85 | reg << 3]);
            self.bytes.extend(displacement.to_le_bytes());
        }
    }

    fn check(&mut self, expr: &Expr, handler: usize) -> Result<(), Diagnostic> {
        let mark = self.frame_size;
        let branch = self.false_branch(expr)?;
        self.frame_size = mark;
        self.trap(branch, expr.pos, handler);
        Ok(())
    }

    fn emit_function(&mut self) -> Result<(), Diagnostic> {
        self.ranges.clear();
        let f = self.function;
        let result = f.locals.len();
        if result > (i32::MAX / 8 - 2) as usize {
            return Err(Diagnostic::new(f.pos, "native frame too large"));
        }
        self.bytes.extend([0x55, 0x48, 0x89, 0xe5]); // push rbp / mov rbp, rsp
        let slots = result - f.params + 1;
        self.frame_size = slots as u32 * 8;
        self.peak = self.frame_size;
        let mut frame_count = None;
        if slots <= 4 && !f.uses_aggregates {
            for _ in 0..slots {
                self.bytes.extend([0x6a, 0]);
            }
        } else {
            self.bytes.push(0xb9);
            frame_count = Some(self.bytes.len());
            self.bytes.extend((slots as u32).to_le_bytes());
            self.bytes
                .extend([0x31, 0xc0, 0x50, 0xff, 0xc9, 0x75, 0xfb]); // zero and touch every slot
        }
        if f.uses_aggregates {
            self.record_slots()?;
        }
        let saved = (f.params..result)
            .rev()
            .take(SAVED.len())
            .filter_map(|id| local_register(f, id));
        for reg in saved.clone() {
            if reg >= 8 {
                self.bytes.push(0x41);
            }
            self.bytes.push(0x50 | (reg & 7)); // push register
        }
        for condition in &f.requires {
            self.check(condition, rt::PRECONDITION)?;
        }
        let fixed = self.frame_size;
        for (slot, expr) in f.entry_values() {
            self.expr(expr)?;
            self.store(slot, expr.ty);
            self.frame_size = fixed;
        }
        self.block(&f.body)?;
        while let Some(site) = self.returns.pop() {
            self.patch(site, self.bytes.len());
        }
        for condition in &f.ensures {
            self.check(condition, rt::POSTCONDITION)?;
        }
        for (id, local) in f.locals.iter().enumerate() {
            if local.ty.is_owner() {
                self.drop_vector(id);
            }
        }
        self.slot(0x8b, result);
        for reg in saved.rev() {
            if reg >= 8 {
                self.bytes.push(0x41);
            }
            self.bytes.push(0x58 | (reg & 7)); // pop register
        }
        self.bytes.extend([0xc9, 0xc3]); // leave / ret
        if let Some(site) = frame_count {
            self.bytes[site..site + 4].copy_from_slice(&(self.peak / 8).to_le_bytes());
        }
        Ok(())
    }

    fn block(&mut self, block: &Block) -> Result<(), Diagnostic> {
        // Aggregate locals outlive their initializers. Temporary values, including
        // call results, are live at most until the enclosing statement finishes.
        let fixed = self.frame_size;
        for stmt in &block.stmts {
            match stmt {
                Stmt::If(cond, yes, no) => {
                    let otherwise = self.test(cond)?;
                    self.block(yes)?;
                    let end = self.branch(&[0xe9]);
                    self.patch(otherwise, self.bytes.len());
                    self.block(no)?;
                    self.patch(end, self.bytes.len());
                }
                Stmt::Return(expr) => {
                    self.expr(expr)?;
                    self.store(self.function.locals.len(), expr.ty);
                    let site = self.branch(&[0xe9]);
                    self.returns.push(site);
                }
                Stmt::Assert(test) => self.check(test, rt::ASSERTION)?,
                Stmt::Eval(expr) => self.expr(expr)?,
                Stmt::Update(id, _, path, value) => self.update(*id, path, value)?,
                Stmt::Let(id, value) => {
                    self.expr(value)?;
                    self.store(*id, value.ty);
                    self.ranges.bind(*id, value);
                }
                Stmt::Assign(id, value) => {
                    self.assign(*id, value)?;
                    self.ranges.forget(*id);
                }
                Stmt::While(cond, invariants, body) => {
                    if invariants.is_empty() {
                        self.vector_loop(cond, body);
                    }
                    // Enter at the test, then take only one branch per iteration.
                    let enter = self.branch(&[0xe9]);
                    let start = self.bytes.len();
                    let guard = self.ranges.enter(cond, &body.stmts);
                    self.block(body)?;
                    self.ranges.exit(guard);
                    self.patch(enter, self.bytes.len());
                    for inv in invariants {
                        self.check(inv, rt::INVARIANT)?;
                    }
                    let repeat = self.false_branch(cond)? ^ 1;
                    self.cursor = None;
                    let distance = start as i64 - self.bytes.len() as i64 - 2;
                    if let Ok(short) = i8::try_from(distance) {
                        self.bytes.extend([repeat - 0x10, short as u8]);
                    } else {
                        let back = self.branch(&[0x0f, repeat]);
                        self.patch(back, start);
                    }
                }
            }
            self.frame_size = fixed;
        }
        if !block.returns {
            for id in block.owned_vectors() {
                self.drop_vector(id);
            }
        }
        Ok(())
    }

    fn assign(&mut self, id: usize, value: &Expr) -> Result<(), Diagnostic> {
        if let Kind::Binary(op @ (Op::Add | Op::Sub), left, right) = &value.kind
            && matches!(left.kind, Kind::Local(slot) if slot == id)
            && matches!(value.ty, Ty::I64 | Ty::U64)
            && let Some(reg) = local_register(self.function, id)
        {
            // A scalar cannot be mutated through the right operand.
            // ADD and SUB use the same opcode difference in both forms.
            let mode = if *op == Op::Add { 0 } else { 0x28 };
            if let Kind::Int(n) = right.kind
                && let Ok(n) = i32::try_from(n)
            {
                if value.ty == Ty::I64 && n == 1 {
                    // INC/DEC set signed overflow but leave unsigned carry unchanged.
                    let step = if *op == Op::Add { 0xc0 } else { 0xc8 };
                    self.bytes.extend([0x48 | reg >> 3, 0xff, step | (reg & 7)]);
                } else {
                    self.signed_immediate(0x81, 0xc0 | mode, reg, n);
                }
            } else {
                self.expr(right)?;
                self.bytes
                    .extend([0x48 | reg >> 3, 0x01 | mode, 0xc0 | (reg & 7)]);
            }
            self.check_arithmetic(value);
            return Ok(());
        }
        self.expr(value)?;
        if value.ty.is_owner() {
            self.bytes.push(0x50);
            self.drop_vector(id);
            self.bytes.push(0x58);
        }
        self.store(id, value.ty);
        Ok(())
    }

    fn drop_vector(&mut self, id: usize) {
        self.slot(0x8d, id);
        self.runtime(rt::VEC_DROP);
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        match &expr.kind {
            Kind::Array(elements) => self.array(expr.ty.array(), elements)?,
            Kind::View(view) => self.view(view, expr.pos)?,
            Kind::Length(base) if matches!(base.ty, Ty::Slice(_)) => {
                self.expr(base)?;
                self.bytes.extend([0x48, 0x8b, 0x40, 8]); // mov rax,[rax + 8]
            }
            Kind::Length(base) => {
                self.expr(base)?;
                self.bytes.push(0xb8);
                self.bytes.extend(base.ty.array().count.to_le_bytes());
            }
            Kind::Index(base, index) if matches!(base.ty, Ty::Slice(_)) => {
                self.expr(base)?;
                self.slice_address(index, expr.pos, expr.ty)?;
                self.load_at(expr.ty, 0);
            }
            Kind::Index(base, index) => {
                self.expr(base)?;
                self.index_address(index, expr.pos, base.ty.array())?;
                self.load_at(expr.ty, 0);
            }
            Kind::Record(fields) => self.construct(expr.ty, fields)?,
            Kind::Field(base, index) => {
                self.expr(base)?;
                self.get_field(base.ty, *index);
            }
            Kind::Str(text) => {
                let site = self.branch(&[0x48, 0x8d, 0x05]); // lea rax, [rip + literal]
                self.literals.push((site, text.clone()));
            }
            Kind::Builtin(builtin, args) => self.builtin(*builtin, args, expr.pos)?,
            Kind::Cast(inner) => {
                self.expr(inner)?;
                if self.ranges.fits(inner, expr.ty) {
                    return Ok(());
                }
                if expr.ty.needs_sign_check(inner.ty) {
                    self.bytes.extend([0x48, 0x85, 0xc0]); // test rax, rax
                    self.trap(0x88, expr.pos, rt::OVERFLOW); // js
                }
                self.check_width(expr.ty, expr.pos);
            }
            Kind::Int(value) => self.immediate(0, *value),
            Kind::Bool(value) => self.bytes.extend([0xb8, *value as u8, 0, 0, 0]),
            Kind::Not(value) => {
                self.expr(value)?;
                self.bytes.extend([0x83, 0xf0, 0x01]); // xor eax, 1
            }
            Kind::Binary(op, left, right) => {
                if *op == Op::Add && self.scaled_add(expr, left, right) {
                    return Ok(());
                }
                if matches!(op, Op::And | Op::Or) {
                    self.expr(left)?;
                    self.bytes.extend([0x48, 0x85, 0xc0]);
                    let end = self.branch(&[0x0f, if *op == Op::And { 0x84 } else { 0x85 }]);
                    self.expr(right)?;
                    self.patch(end, self.bytes.len());
                } else if matches!(op, Op::Div | Op::Rem)
                    && left.ty == Ty::I64
                    && let Kind::Int(d) = right.kind
                    && d > 0
                {
                    self.expr(left)?;
                    self.positive_divisor(*op, d);
                } else if *op == Op::BitAnd
                    && left.ty == Ty::I64
                    && let Kind::Int(value) = right.kind
                    && let Ok(mask) = u32::try_from(value)
                {
                    self.expr(left)?;
                    match mask {
                        0xff => self.extend(Ty::U8),
                        0xffff => self.extend(Ty::U16),
                        u32::MAX => self.extend(Ty::U32),
                        _ => {
                            self.bytes.push(0x25); // and eax, imm32
                            self.bytes.extend(mask.to_le_bytes());
                        }
                    }
                } else if let Kind::Int(value) = right.kind
                    && let Ok(n) = i32::try_from(value)
                    && (matches!(op, Op::Add | Op::Sub) || (*op == Op::Mul && left.ty.signed()))
                {
                    if *op == Op::Mul
                        && let Kind::Local(id) = left.kind
                        && let Some(reg) = local_register(self.function, id)
                    {
                        self.signed_immediate(0x69, 0xc0, reg, n); // imul rax, reg, n
                    } else {
                        self.expr(left)?;
                        self.arithmetic_immediate(*op, n);
                    }
                    self.check_arithmetic(expr);
                } else if matches!(op, Op::Add | Op::Sub)
                    && let Kind::Local(id) = right.kind
                {
                    self.expr(left)?;
                    self.frame(if *op == Op::Add { 0x03 } else { 0x2b }, id, 0);
                    self.check_arithmetic(expr);
                } else {
                    self.operands(left, right)?;
                    self.binary(*op, left.ty, expr);
                }
            }
            Kind::Neg(value) => {
                self.expr(value)?;
                self.bytes.extend([0x48, 0xf7, 0xd8]); // neg rax
                self.check_arithmetic(expr);
            }
            Kind::Unit => self.bytes.extend([0x31, 0xc0]),
            Kind::Call(id, args) => self.call(*id, args)?,
            Kind::Local(id) if expr.ty.is_owner() => {
                self.slot(0x8d, *id);
                self.bytes.extend([0x48, 0x89, 0xc1, 0x48, 0x8b, 0x01]); // mov rcx, rax / mov rax, [rcx]
                self.bytes.extend([0x48, 0xc7, 0x01, 0, 0, 0, 0]); // clear the moved-from owner
            }
            Kind::Local(id) => self.slot(0x8b, *id),
            Kind::Borrow(id) => self.borrow(*id, 0),
            Kind::Result if expr.ty.is_vector_borrow() => {
                self.slot(0x8d, self.function.locals.len())
            }
            Kind::Result => self.slot(0x8b, self.function.locals.len()),
        }
        Ok(())
    }

    fn immediate(&mut self, reg: u8, value: i64) {
        if let Ok(n) = u32::try_from(value) {
            self.bytes.push(0xb8 | reg); // mov r32, imm32 zero-extends
            self.bytes.extend(n.to_le_bytes());
        } else {
            self.bytes.extend([0x48, 0xb8 | reg]);
            self.bytes.extend(value.to_le_bytes());
        }
    }

    fn scaled_add(&mut self, sum: &Expr, a: &Expr, b: &Expr) -> bool {
        let (base, product) = if matches!(a.kind, Kind::Local(_)) {
            (a, b)
        } else {
            (b, a)
        };
        let Kind::Local(base) = base.kind else {
            return false;
        };
        let Kind::Binary(Op::Mul, left, right) = &product.kind else {
            return false;
        };
        let (id, factor) = match (&left.kind, &right.kind) {
            (Kind::Local(id), Kind::Int(n)) | (Kind::Int(n), Kind::Local(id)) => (*id, *n),
            _ => return false,
        };
        let Some(base) = local_register(self.function, base) else {
            return false;
        };
        let Some(index) = local_register(self.function, id) else {
            return false;
        };
        // LEA computes modulo 2^64. Prove both source operations before fusing.
        let Some(shift) = (1..=3).find(|s| factor.abs_diff(1 << s) <= 1) else {
            return false;
        };
        if !self.ranges.safe(sum) {
            return false;
        }
        let rex = 0x48 | ((index >> 3) << 1) | (base >> 3);
        let sib = shift << 6 | (index & 7) << 3 | (base & 7);
        if base & 7 == 5 {
            self.bytes.extend([rex, 0x8d, 0x44, sib, 0]); // r13 needs an explicit displacement
        } else {
            self.bytes.extend([rex, 0x8d, 0x04, sib]);
        }
        // A coefficient one away from a hardware scale needs one correction.
        let delta = factor - (1 << shift);
        if delta != 0 {
            self.frame(if delta > 0 { 0x03 } else { 0x2b }, id, 0);
        }
        true
    }

    fn arithmetic_immediate(&mut self, op: Op, n: i32) {
        // Both operand encodings sign-extend to 64 bits and set overflow flags.
        let (opcode, modrm) = match op {
            Op::Add => (0x81, 0xc0),
            Op::Sub => (0x81, 0xe8),
            Op::Mul => (0x69, 0xc0), // imul rax, rax, n
            _ => unreachable!(),
        };
        self.signed_immediate(opcode, modrm, 0, n);
    }

    fn signed_immediate(&mut self, opcode: u8, mode: u8, reg: u8, n: i32) {
        let rex = 0x48 | (reg >> 3);
        let modrm = mode | (reg & 7);
        if let Ok(short) = i8::try_from(n) {
            self.bytes.extend([rex, opcode | 2, modrm, short as u8]);
        } else {
            self.bytes.extend([rex, opcode, modrm]);
            self.bytes.extend(n.to_le_bytes());
        }
    }

    fn operands(&mut self, left: &Expr, right: &Expr) -> Result<(), Diagnostic> {
        let scalar = |expr: &Expr| {
            matches!(
                expr.kind,
                Kind::Int(_) | Kind::Bool(_) | Kind::Local(_) | Kind::Result
            )
        };
        // A scalar leaf has no effects or traps and cannot be modified through
        // a call borrow. All other operands must still run left to right.
        if scalar(left) && !scalar(right) {
            self.expr(right)?;
            self.bytes.extend([0x48, 0x89, 0xc1]); // mov rcx, rax
            return self.expr(left);
        }
        self.expr(left)?;
        match right.kind {
            Kind::Int(n) => self.immediate(1, n),
            Kind::Bool(b) => self.immediate(1, i64::from(b)),
            Kind::Local(id) => self.frame(0x8b, id, 1),
            Kind::Result => self.frame(0x8b, self.function.locals.len(), 1),
            _ => {
                self.bytes.push(0x50); // push rax
                self.expr(right)?;
                self.bytes.extend([0x48, 0x89, 0xc1, 0x58]); // mov rcx, rax / pop rax
            }
        }
        Ok(())
    }

    fn builtin(&mut self, builtin: Builtin, args: &[Expr], pos: usize) -> Result<(), Diagnostic> {
        use Builtin::*;
        match builtin {
            Host(op) => {
                for arg in args {
                    self.expr(arg)?;
                    self.bytes.push(0x50);
                }
                // Pop the arguments into rdi, rsi, rdx. The source offset follows in ecx.
                self.bytes.extend(&[0x5a, 0x5e, 0x5f][3 - args.len()..]);
                if op != HostOp::ArgCount {
                    self.bytes.push(0xb9);
                    self.source_position(pos);
                }
                self.runtime(match op {
                    HostOp::WriteStderr => rt::PROCESS_WRITE_STDERR,
                    HostOp::ProcessImage => rt::PROCESS_IMAGE,
                    HostOp::ProcessRun(ProcessMode::Path) => rt::PROCESS_RUN,
                    HostOp::ProcessRun(ProcessMode::Quiet) => rt::PROCESS_RUN_QUIET,
                    HostOp::ProcessRun(ProcessMode::Image) => rt::PROCESS_RUN_IMAGE,
                    HostOp::ProcessRun(ProcessMode::Files) => rt::PROCESS_RUN_FILES,
                    HostOp::ArgCount => rt::ARG_COUNT,
                    HostOp::Arg => rt::ARG,
                    HostOp::EnvVar => rt::ENV_VAR,
                    HostOp::File(op) => match op {
                        FileOp::ReadFile => rt::FS_READ,
                        FileOp::ReadPrivate => rt::FS_READ_PRIVATE,
                        FileOp::ListDir => rt::FS_LIST,
                        FileOp::ReplaceFile => rt::FS_REPLACE,
                        FileOp::CreateFile => rt::FS_CREATE,
                        FileOp::PublishFile => rt::FS_PUBLISH,
                        FileOp::SameFile => rt::FS_SAME_FILE,
                        FileOp::CreateDir => rt::FS_MKDIR,
                        FileOp::PrivateDir => rt::FS_PRIVATE_DIR,
                        FileOp::CurrentDir => rt::FS_CWD,
                        FileOp::Lock => rt::FS_LOCK,
                        FileOp::Unlock => rt::FS_UNLOCK,
                    },
                });
            }
            Read => self.io(rt::READ_BYTE, pos),
            Write | WriteErr => {
                self.expr(&args[0])?;
                self.bytes.extend([0x48, 0x3d, 0xff, 0, 0, 0]); // cmp rax, 255
                self.trap(0x87, pos, rt::BYTE_RANGE);
                self.io(
                    if builtin == WriteErr {
                        rt::WRITE_ERROR_BYTE
                    } else {
                        rt::WRITE_BYTE
                    },
                    pos,
                );
            }
            Print | Println => {
                self.expr(&args[0])?;
                if args[0].ty == Ty::Str {
                    self.io(rt::PRINT_TEXT, pos);
                    if builtin == Println {
                        self.bytes.extend([0xb8, 10, 0, 0, 0]);
                        self.io(rt::WRITE_BYTE, pos);
                    }
                } else {
                    self.print_number(builtin == Println, pos);
                }
            }
            TextLen => {
                self.expr(&args[0])?;
                self.bytes.extend([0x48, 0x8b, 0x00]);
            }
            TextByte => {
                self.expr(&args[0])?;
                self.bytes.push(0x50);
                self.expr(&args[1])?;
                self.bytes.extend([0x59, 0x48, 0x3b, 0x01]); // pop rcx / cmp rax, [rcx]
                self.trap(0x83, pos, rt::TEXT_BOUNDS);
                self.bytes.extend([0x0f, 0xb6, 0x44, 0x01, 8]); // movzx eax, [rcx+rax+8]
            }
            VecNew => self.bytes.extend([0x31, 0xc0]),
            VecLen | VecPop | VecPush | VecGet | VecSet => self.vector(builtin, args, pos)?,
        }
        Ok(())
    }

    fn extend(&mut self, ty: Ty) {
        self.bytes.extend_from_slice(match ty {
            Ty::I8 => &[0x48, 0x0f, 0xbe, 0xc0],  // movsx rax, al
            Ty::I16 => &[0x48, 0x0f, 0xbf, 0xc0], // movsx rax, ax
            Ty::I32 => &[0x48, 0x63, 0xc0],       // movsxd rax, eax
            Ty::U8 => &[0x0f, 0xb6, 0xc0],        // movzx eax, al
            Ty::U16 => &[0x0f, 0xb7, 0xc0],       // movzx eax, ax
            Ty::U32 => &[0x89, 0xc0],             // mov eax, eax
            Ty::I64 | Ty::U64 => &[],
            _ => unreachable!("expected integer type"),
        });
    }

    fn check_width(&mut self, ty: Ty, pos: usize) {
        if ty.bits() < 64 {
            self.bytes.extend([0x48, 0x89, 0xc1]); // mov rcx, rax
            self.extend(ty);
            self.bytes.extend([0x48, 0x39, 0xc8]); // cmp rax, rcx
            self.trap(0x85, pos, rt::OVERFLOW);
        }
    }

    fn check_arithmetic(&mut self, expr: &Expr) {
        if self.ranges.safe(expr) {
            return;
        }
        let (ty, pos) = (expr.ty, expr.pos);
        // Signed operations set overflow, unsigned operations set carry.
        self.trap(if ty.signed() { 0x80 } else { 0x82 }, pos, rt::OVERFLOW);
        self.check_width(ty, pos);
    }

    fn binary(&mut self, op: Op, ty: Ty, expr: &Expr) {
        let pos = expr.pos;
        use Op::*;
        match op {
            BitAnd => return self.bytes.extend([0x48, 0x21, 0xc8]), // and rax, rcx
            BitOr => return self.bytes.extend([0x48, 0x09, 0xc8]),  // or rax, rcx
            BitXor => return self.bytes.extend([0x48, 0x31, 0xc8]), // xor rax, rcx
            Shl | Shr => {
                self.bytes.extend([0x48, 0x83, 0xf9, ty.bits() as u8]); // cmp rcx, width
                self.trap(0x83, pos, rt::SHIFT_RANGE); // jae rejects negative counts too
                let shift = match op {
                    Shl => 0xe0,              // shl rax, cl
                    _ if ty.signed() => 0xf8, // sar rax, cl
                    _ => 0xe8,                // shr rax, cl
                };
                self.bytes.extend([0x48, 0xd3, shift]);
                if op == Shl {
                    self.extend(ty);
                }
                return;
            }
            Add => self.bytes.extend([0x48, 0x01, 0xc8]),
            Sub => self.bytes.extend([0x48, 0x29, 0xc8]),
            Mul if ty.signed() => self.bytes.extend([0x48, 0x0f, 0xaf, 0xc1]), // imul rax, rcx
            Mul => self.bytes.extend([0x48, 0xf7, 0xe1]),                      // mul rcx
            Div | Rem => return self.divide(op, ty, pos),
            Eq | Ne | Lt | Le | Gt | Ge => {
                let set = 0x90 | comparison(op, ty).unwrap();
                self.bytes.extend([0x48, 0x39, 0xc8]); // cmp rax, rcx
                self.bytes.extend([0x0f, set, 0xc0, 0x0f, 0xb6, 0xc0]); // setcc al / movzx eax, al
                return;
            }
            And | Or => unreachable!("short circuit"),
        }
        self.check_arithmetic(expr);
    }
}
