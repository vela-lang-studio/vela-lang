# 独立开发 Xeno 库

`xeno init --lib NAME` 创建 `Xeno.toml`、`Xeno.lock` 和 `src/lib.xeno`。生成的 `pub fn answer()` 有后置条件 `ensures result == 42;`，函数体显式写出 `return 42;`。用 `--name` 可另选包名，省略目录时在当前目录初始化。应用和库的初始化都会先检查两种入口、清单和锁，遇到已有文件、目录或悬空符号链接会拒绝覆盖。

## 入口与锁

| 用法 | 读取的源码 | 入口规则 |
| --- | --- | --- |
| 根目录有 `src/main.xeno` | `src/main.xeno` | 应用必须定义 `main`。即使同时存在库入口，仍按原来的应用规则处理 |
| 根目录只有库入口 | `src/lib.xeno` | 库禁止定义 `main`，允许只声明结构体 |
| 作为依赖使用 | `src/lib.xeno` | 调用方只能访问直接依赖中用 `pub` 公开的声明 |
| 直接传入源文件路径 | 该文件 | 采用单文件规则，不解析项目依赖 |

使用 `check --lib`、`verify --lib` 或 `build --lib` 可显式选择项目中的 `src/lib.xeno`，缺少库入口时直接报错。此选项不能用于单文件或 `run`。

项目的 `verify`、`build --verified` 和 `build --total` 在成功摘要中标明根入口。双入口项目按应用规则验证 `src/main.xeno` 和所选依赖图，根目录的 `src/lib.xeno` 不在这份证明里。用 `--lib` 选择后仅验证库入口和它的依赖，作为依赖被选择时则随调用方一起检查。

不需要新清单字段。现有库在自己的目录执行 `xeno lock` 即可生成格式 1 的锁。根库支持与应用相同的 [`add` 和 `remove`](project-deps.md)、`tree`、`lock`、`update`、`check` 与 `verify`。每个项目独立使用根目录的锁和 `vendor/`，不会合并依赖库目录里的锁。版本依赖必须在当前根的本地版本库里可用。路径依赖相对于声明它的清单解析。

根入口改名后，依赖图没有变化时可继续用 `--locked`。入口文件名已纳入构建指纹，即使内容相同也不能复用另一种入口的产物。[版本库的内容摘要](packages.md#锁文件)仍只覆盖清单和库源码的原始字节。

## 同一项目同时提供应用和库

两个入口共享清单和锁，分别计算缓存指纹。两次构建相同的输出类型时，用 `-o` 保留两份文件。以下命令在仓库根目录运行，假定已构建发布版种子。Rust 接口 `xeno::project::Entry::Library.resolve` 对应显式选择，`resolve` 函数仍默认选择应用。

```sh
set -eu
v="${CARGO_TARGET_DIR:-$PWD/target}/release/xeno"
d="$(mktemp -d)"
export XENO_CACHE_DIR="$d/cache"
"$v" init "$d/dual"
cat >"$d/dual/src/lib.xeno" <<'XENO'
pub fn next() -> i64
    ensures result == 43;
{
    return 43;
}
XENO
"$v" check "$d/dual" --lib --locked
"$v" verify "$d/dual" --lib --locked --total
"$v" verify "$d/dual" --locked --total
"$v" build "$d/dual" --emit wasm --locked --lib -o "$d/dual-lib.wasm"
"$v" build "$d/dual" --emit wasm --locked -o "$d/dual-app.wasm"
```

## 从两个库到应用

从仓库根目录执行，需有种子依赖、Z3 和 Node.js。下面创建临时项目，`calc` 的 `next` 依靠 `units` 提供的契约证明加一不会溢出。消费应用只声明 `calc`，通过它间接调用 `units`。

```sh
set -eu
cargo build --release --offline --locked
xeno="${CARGO_TARGET_DIR:-$PWD/target}/release/xeno"
demo=$(mktemp -d)
export XENO_CACHE_DIR="$demo/cache"
"$xeno" init --lib "$demo/units"
"$xeno" init --lib "$demo/calc"
"$xeno" add units --path ../units --project "$demo/calc"
cat >"$demo/calc/src/lib.xeno" <<'XENO'
pub fn next() -> i64
    ensures result == 43;
{
    return units::answer() + 1;
}
XENO
"$xeno" check "$demo/calc" --locked
"$xeno" verify "$demo/calc" --total --locked --emit-smt "$demo/calc.smt2"
z3 "$demo/calc.smt2"
"$xeno" build "$demo/calc" --emit wasm --total --locked
node -e 'const bytes = require("fs").readFileSync(process.argv[1])
const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
if (api.next() !== 43n || api.answer !== undefined) process.exit(1)' "$demo/calc/.xeno/calc.wasm"
"$xeno" init "$demo/app"
"$xeno" add calc --path ../calc --project "$demo/app"
echo 'fn main() -> i64 ensures result == 43; { return calc::next(); }' >"$demo/app/src/main.xeno"
"$xeno" tree "$demo/app" --locked
"$xeno" verify "$demo/app" --total --locked
"$xeno" run "$demo/app" --offline --locked
```

应用输出 `43`。库的 5 次 SMT 查询重放为 `sat unsat sat unsat unsat`，对应两个函数的入口可满足性、两个后置条件和一次加法安全检查。应用多检查一个函数和一个后置条件，共 7 次查询。

## 构建目标

纯 Xeno 项目消费库时，直接从源码和依赖图构建。库项目没有可执行入口，`run`、`run --jit`、默认 `build` 和 `build --release` 都会拒绝。用 `build --emit` 显式选择产物。以下是以 `calc` 为根库时的默认路径。

| 目标 | 输出 | 对外可见的内容 |
| --- | --- | --- |
| `wasm` | `.xeno/calc.wasm` | 根库公开的标量函数，允许无值返回。私有函数、依赖函数和标准库函数仅在模块内使用。[Wasm 的诊断全局、类型和导入限制](wasm.md)不变 |
| `header` | `.xeno/calc.xeno.h` | 整个依赖图的 C 导入、导出声明以及相关结构体布局。普通 `pub fn` 不生成 C 声明 |
| `obj` | `.xeno/calc.o` | 可链接的 C ABI 对象，整个图至少有一个 `pub extern "C" fn` |
| `shared` | `.xeno/libcalc.so` | [共享库](linking.md)，包含可供动态加载的 C 导出，链接时检查所用外部符号 |
| `static` | `.xeno/libcalc.a` | [静态库](static-libraries.md)，按需提取的归档成员，外部引用由最终链接解析 |
| `freestanding` | `.xeno/calc.bare.o` | 无宿主对象，另受[原生后端限制](native.md)，发布前检查未定义符号 |
| `c` | `.xeno/calc.c` | 按普通对象要求生成 C11 翻译单元，省去应用的入口函数 |

库的默认头文件后缀是 `.xeno.h`，避免包名 `stdint` 或 `stddef` 覆盖 C 标准头文件。显式使用 `-o` 时也请避开已有系统头文件名。应用和单文件模式保留原有的 `.h` 默认后缀。

接上例，用独立的 C 调用者链接库。以下命令将临时项目中的 `calc` 改为显式导出 C 符号。涉及原生 C ABI 的程序不能构建为 Wasm。

```sh
cat >"$demo/calc/src/lib.xeno" <<'XENO'
pub extern "C" fn calc_next() -> i64
    ensures result == 43;
{
    return units::answer() + 1;
}
XENO
"$xeno" build "$demo/calc" --locked --emit header
"$xeno" build "$demo/calc" --locked --emit obj --total
cat >"$demo/client.c" <<'C'
#include "calc.xeno.h"
int main(void) { return calc_next() == 43 ? 0 : 1; }
C
cc -std=c11 -I"$demo/calc/.xeno" "$demo/client.c" "$demo/calc/.xeno/calc.o" -o "$demo/client"
"$demo/client"
```

`--verified` 和 `--total` 先重新验证当前项目快照，覆盖库和依赖中未被调用的函数。实际 C 导入仍然需要显式信任，并会阻止验证。验证结论限于[受检 IR](verification.md)。C 编译器、链接器和 Wasm 引擎仍受信任。[`certified-obj` 和 `verify --object`](certificates.md)仅接收单个源码文件。

## 复验与架构复查

```sh
cargo test --offline --locked --test project_libraries --test project --test project_deps \
    --test project_driver --test driver --test incremental --test wasm --test native
```

[库项目测试](../tests/project_libraries.rs)覆盖从旧清单建锁、增删路径依赖、跨包总正确性验证、应用消费生成的库、真实 C 链接和独立 Wasm 实例化。另在 Linux x86-64 上核对了两种初始化模式、四个保留路径和三类已有目录项的全部 24 种组合，原文件均保持不变。

独立版本图实验让 `calc` 和消费应用分别锁定 `units 0.1.0`、`units 0.1.1`。在库中执行 `update` 后，应用锁逐字节不变。解释器、JIT、开发 ELF 和优化 ELF 都输出 `43`。给库根下的版本依赖追加一个未调用且后置条件为假的函数，`--locked` 首先拒绝摘要变更。实验中显式更新锁并生成普通 Wasm 后，再次普通构建命中缓存。此时验证构建仍报告该函数的反例，保留已有输出。

独立 Wasm 实验枚举四个函数的 16 种公开组合，根库和依赖各自选择是否调用标准库，得到 64 个库模块。再加入四个同时有两种入口的应用和一个只声明结构体的根库。Node.js 实例化全部 69 个模块，检查导出名和 132 次调用结果。重复构建 64 个库模块均命中缓存。

跨包 C ABI 实验让根库按值接收路径依赖声明的结构体 `Frame { tag: u16, data: [u8; 4], sequence: u32 }`。被调用的库函数按大端顺序写入中间两个字节。契约要求读回原值，首尾字节和其他字段不变。Z3 重放 58 次查询，得到 2 个 `sat` 和 56 个 `unsat`。GCC 与 Clang 各生成普通对象和无宿主对象，再分别由两者编译的 C 调用者链接。8 种组合各穷举全部 65,536 个 `u16` 值，合计 524,288 次调用通过。两个无宿主对象的 `nm -u` 均无输出。该实验固定了输入结构体的初值。

按 improve-codebase-architecture 复查时发现两个入口容易混淆。绑定器原先从依赖顺序推断最后一个包必须有 `main`，缓存也无法区分同一份源码的两种入口。现在[项目模块](../src/project/mod.rs)统一选定入口，[绑定器](../src/frontend/bind.rs)直接读取快照中的包角色，诊断记录根源码的偏移。函数公开性在受检 IR 中保存一次，供跨包检查、增量链接和 Wasm 导出共用。Rust 调用者可以用 `project::init_library` 写入清单和源码，再用 `project::resolve` 建锁。已有的 `Project::app()` 仍返回根包，可用 `Package::is_library()` 判断其种类。
