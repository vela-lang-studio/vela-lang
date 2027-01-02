use super::{Body, Empty, I, wasm};
use crate::ir::{Builtin, Expr, Ty};

pub(super) fn decimal_printer(write: u32, this: u32) -> wasm::Function {
    use I::*;
    let mut f = wasm::Function::new([]);
    // Unsigned magnitude represents even the absolute value of i64::MIN.
    for op in [
        LocalGet(0),
        I64Const(0),
        I64LtS,
        If(Empty),
        I32Const(45),
        Call(write),
        I64Const(0),
        LocalGet(0),
        I64Sub,
        LocalSet(0),
        End,
        LocalGet(0),
        I64Const(10),
        I64GeU,
        If(Empty),
        LocalGet(0),
        I64Const(10),
        I64DivU,
        Call(this),
        End,
        LocalGet(0),
        I64Const(10),
        I64RemU,
        I32WrapI64,
        I32Const(48),
        I32Add,
        Call(write),
        End,
    ] {
        f.instruction(&op);
    }
    f
}

impl Body<'_> {
    pub(super) fn builtin(&mut self, builtin: Builtin, args: &[Expr], pos: usize) {
        use I::*;
        let (text, index) = (self.temp, self.temp + 1);
        let io = matches!(
            builtin,
            Builtin::Read | Builtin::Write | Builtin::WriteErr | Builtin::Print | Builtin::Println
        );
        if io {
            self.seq(&[I64Const((pos as i64) << 8), GlobalSet(0)]);
        }
        match builtin {
            Builtin::Host(_) => unreachable!("host operations are rejected during Wasm planning"),
            Builtin::VecNew => self.vec_new(),
            Builtin::VecLen => self.vec_len(),
            Builtin::VecGet | Builtin::VecSet => self.vec_access(pos, builtin == Builtin::VecSet),
            Builtin::VecPush => self.vec_push(pos),
            Builtin::VecPop => self.vec_pop(pos),
            Builtin::Read => {
                self.seq(&[
                    Call(0),
                    I64ExtendI32S,
                    LocalTee(self.temp),
                    I64Const(1),
                    I64Add,
                    I64Const(256),
                    I64GtU,
                ]);
                self.trap_if(pos, "byte out of range");
                self.emit(LocalGet(self.temp));
            }
            Builtin::Write | Builtin::WriteErr => {
                self.seq(&[LocalTee(self.temp), I64Const(255), I64GtU]);
                self.trap_if(pos, "byte out of range");
                self.seq(&[LocalGet(self.temp), I32WrapI64]);
                if builtin == Builtin::Write {
                    self.emit(Call(self.write_id));
                } else {
                    self.seq(&[
                        Call(self.write_err_id),
                        I64ExtendI32U,
                        LocalTee(self.temp),
                        I64Const(1),
                        I64GtU,
                    ]);
                    self.trap_if(pos, "invalid write_err result");
                    self.seq(&[LocalGet(self.temp), I32WrapI64]);
                }
            }
            Builtin::Print | Builtin::Println => {
                if args[0].ty == Ty::Str {
                    self.strings.get_or_insert_default();
                    self.seq(&[
                        LocalSet(text),
                        I64Const(0),
                        LocalSet(index),
                        Loop(Empty),
                        LocalGet(index),
                        LocalGet(text),
                        I64Const(32),
                        I64ShrU,
                        I64LtU,
                        If(Empty),
                        LocalGet(text),
                        I32WrapI64,
                        LocalGet(index),
                        I32WrapI64,
                        I32Add,
                        I32Load8U(wasm::MemArg {
                            offset: 0,
                            align: 0,
                            memory_index: 0,
                        }),
                        Call(self.write_id),
                        LocalGet(index),
                        I64Const(1),
                        I64Add,
                        LocalSet(index),
                        Br(1),
                        End,
                        End,
                    ]);
                } else {
                    self.emit(Call(self.decimal_id));
                }
                if builtin == Builtin::Println {
                    self.seq(&[I32Const(10), Call(self.write_id)]);
                }
            }
            Builtin::TextLen => self.seq(&[I64Const(32), I64ShrU]),
            Builtin::TextByte => {
                self.strings.get_or_insert_default();
                self.seq(&[
                    LocalSet(index),
                    LocalTee(text),
                    I64Const(32),
                    I64ShrU,
                    LocalGet(index),
                    I64LeU,
                ]);
                self.trap_if(pos, "text index out of bounds");
                self.seq(&[
                    LocalGet(text),
                    I32WrapI64,
                    LocalGet(index),
                    I32WrapI64,
                    I32Add,
                    I64Load8U(wasm::MemArg {
                        offset: 0,
                        align: 0,
                        memory_index: 0,
                    }),
                ]);
            }
        }
        if io {
            self.seq(&[I64Const(0), GlobalSet(0)]);
        }
    }
}
