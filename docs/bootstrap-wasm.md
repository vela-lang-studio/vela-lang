# 用 Xeno 生成 WebAssembly 并重建编译器

[Wasm 后端](../bootstrap/backends/wasm/)从经过共享前端检查的程序生成标准 Wasm 字节。它可以在原生程序或支持 Wasm GC 的引擎里运行。模块生成过程不依赖 Node.js。本文记录 [V05–V10、V16–V18](requirements.md) 的自举和执行证据。

## 在引擎内重建两次

在 Linux x86-64 仓库根目录执行。初始打包需要 Python 3，种子构建需要已缓存的 Cargo 依赖。复验使用 Node.js 24.20.0。先让 Rust 种子把 Xeno 编译器编译成 Wasm。此后由引擎运行新生成的编译器，输入相同的编译器源码。第二代与第三代须逐字节相等。再用第三代编译带切片的字节序示例和原始字节反转示例，预期依次输出 `42`、`cba`。

```sh
set -eu
cargo build --release --offline --locked
seed="${CARGO_TARGET_DIR:-target}/release/xeno"
work=$(mktemp -d)
scripts/bootstrap-native-source.py --wasm > "$work/compiler.xeno"
"$seed" build "$work/compiler.xeno" --emit wasm -o "$work/stage1.wasm"
node --liftoff-only scripts/wasm.cjs "$work/stage1.wasm" < "$work/compiler.xeno" > "$work/stage2.wasm"
node --liftoff-only scripts/wasm.cjs "$work/stage2.wasm" < "$work/compiler.xeno" > "$work/stage3.wasm"
cmp "$work/stage2.wasm" "$work/stage3.wasm"
node --liftoff-only scripts/wasm.cjs "$work/stage3.wasm" < examples/verified/packed_frame.xeno > "$work/frame.wasm"
node --liftoff-only scripts/wasm.cjs "$work/frame.wasm"
node --liftoff-only scripts/wasm.cjs "$work/stage3.wasm" < examples/bytes.xeno > "$work/bytes.wasm"
printf abc | node --liftoff-only scripts/wasm.cjs "$work/bytes.wasm"
printf '\n'
wc -c "$work/stage2.wasm" "$work/stage3.wasm"
```

在提交 `79eda2f` 上，第二、三代模块各为 146,551 字节。打包输入随前端和后端改变，复验比较同一源码连续两代的字节，不要求历史大小固定。运行器按需提供读写字节的接口。编译失败会在标准输出写入诊断并以非零状态退出，保存产物前须检查状态。

## 驱动接口和执行范围

[目标清单](../bootstrap/targets/wasm)选择共享前端、独立生成器和流入口。[多包驱动](bootstrap-toolchain.md)让 JIT 和模块生成共用一次受检函数遍历。其他驱动可保留前端与后端清单并更换最后的入口文件，调用 `compile_wasm(input: Vec<i64>) -> Vec<i64>`。输入输出各用一个元素表示一个字节。输入可以是单文件源码，也可以是[应用帧](bootstrap-modules.md)或[库帧](bootstrap-libraries.md)。成功返回时模块已经完整组装，调用方只需保存字节或交给执行引擎。

- 单文件导出标量签名的函数，项目应用只导出根入口，项目库只导出根包具有标量签名的公开函数。无入口的模块可由宿主直接调用其导出函数。独立运行脚本要求 `main`。C ABI、`env` 和 `fs` 等宿主专用操作在生成阶段被拒绝。
- 八种定宽整数用 `i64` 槽保存，布尔值用 `i32`。入口检查布尔值及窄整数范围。模块自身检查算术、移位、转换和下标。所有返回路径汇合后检查后置条件。前置条件、`old`、循环不变式与断言同样在执行时检查。写入范围与下降量不在运行时求值。静态证明另见[自举验证器](bootstrap-verification.md)。
- UTF-8 字符串保存在私有固定线性内存。十进制输出在模块内部完成，按生成的函数体实际使用的接口依次导入 `xeno.read`、`xeno.write` 和 `xeno.write_err`。陷阱按[种子约定](wasm.md)使用 `xeno.fault` 及 `xeno.errors` 传递源码字节位置与消息。
- 整数向量、数组、切片和结构体使用引擎的 GC 类型。可写数组借用先分离旧值，切片重借用保留同一缓冲区。结构体按源码顺序计算字段，按声明顺序构造不可变值。字段更新仅重建受影响的路径。字段编号取自共享类型表，不读取主机内存布局。
- 按当前引擎限制拒绝超过 1,000 个参数、50,000 个局部槽或 10,000 个运行时结构体字段的输入。槽数包含参数、程序绑定和后端实际分配的临时量。仅用于布局查询的类型不占用运行时结构体。其他资源上限取决于引擎。

## 独立的诊断字节

`io::write_err(byte: i64) -> bool` 用 `xeno.write_err(i32) -> i32` 传出一个字节。宿主返回 1 表示写入成功，0 表示失败。返回 0 时程序仍可继续执行。该导入不授予进程、文件或参数访问能力。Wasm 和 JIT 仍拒绝 `process::write_stderr`。

- 输入超出 `0..255` 时，模块在调用宿主前触发 `byte out of range`。宿主交给 Wasm 的 `i32` 既非 0 也非 1 时，触发 `invalid write_err result`。JavaScript 到 `i32` 的转换发生在此检查之前。
- `xeno.fault` 的高位记录调用处的源码字节偏移，低八位分别为 9 和 16。正常返回时清零。只有使用这个导入的模块在 `xeno.errors` 末尾追加第 16 项。
- 用上文的第三代编译器生成只有一个导入的模块。宿主记录实际收取的字节，下面的断言同时检查写入失败、成功和越界拒绝。

```sh
printf 'fn send(b: i64) -> bool { return io::write_err(b); }\n' > "$work/send.xeno"
node --liftoff-only scripts/wasm.cjs "$work/stage3.wasm" < "$work/send.xeno" > "$work/send.wasm"
node - "$work/send.wasm" <<'JS'
const fs = require("node:fs")
const assert = require("node:assert/strict")
const m = new WebAssembly.Module(fs.readFileSync(process.argv[2]))
assert.deepEqual(WebAssembly.Module.imports(m).map(i => [i.module, i.name]), [["xeno", "write_err"]])
const seen = []
const {send} = new WebAssembly.Instance(m, {xeno: {
  write_err(b) { seen.push(b); return b === 255 ? 1 : 0 }
}}).exports
assert.equal(send(0n), 0)
assert.equal(send(255n), 1)
assert.throws(() => send(256n), WebAssembly.RuntimeError)
assert.deepEqual(seen, [0, 255])
JS
```

## 对照与复查

以下命令还需要可用的系统 C 编译器与 Clang。

```sh
cargo test --release --offline --locked --test bootstrap_wasm --test bootstrap_wasm_self --test packaging
CC=clang cargo test --release --offline --locked --test bootstrap_wasm second_generations
```

[语义回归](../tests/bootstrap_wasm.rs)独立验证模块并从 JavaScript 传入参数，比较 Rust 解释器输出、原始字节和陷阱位置。两条原生自举路径各自用二代编译器构建 Wasm 生成器，对照 `examples/verified` 的全部源码、计数、定宽整数、锁定离线三包项目和拒绝宿主操作的反例。执行生成器时将 `PATH` 设为 `/nonexistent`。

[固定点与规模回归](../tests/bootstrap_wasm_self.rs)检查不同种子路径的结果相等，并实跑 12,500 次结构体构造和更新、12,500 次短期切片访问及大布局查询。复查修复了临时槽耗尽和共享流入口误发中间标记的问题。后端负责模块编码，宿主负责引擎选择、字节流与错误展示。仍需信任前端、生成器、引擎和宿主。固定点能够检验重建稳定性，无法排除各代共有的错误。

诊断字节的架构复查确认，导入签名与状态值检查集中在 [io.xeno](../bootstrap/backends/wasm/io.xeno)，[module.xeno](../bootstrap/backends/wasm/module.xeno) 统一计算首个用户函数索引。对照 `3b7c46e` 与 `5915d81`，19 个既有样例和 48 个未使用诊断的组合程序生成的模块逐字节相同。八种导入组合在 12 种函数数量下分别实跑两种宿主返回值，共 192 次，含函数索引跨过 127 的情形。独立复核还检查了临时槽复用、陷阱位置和十进制打印。宿主报告的成功与实际写入是否一致仍由宿主保证。
