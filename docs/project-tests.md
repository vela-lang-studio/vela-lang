# 用 Xeno 测试项目

在项目根目录创建 `tests/`，每个 `.xeno` 文件写一个独立的 `fn main()`。用 `assert 条件;` 检查预期值，显式写出 `return;`。运行 `xeno test --locked --offline` 即可按文件名顺序测试。加 `--total` 会在执行之前验证所有测试、被测库和依赖的受检 IR，包括循环和递归的终止性。

```text
xeno test [project] [--jit | --native] [--verified] [--total] [--locked] [--offline]
```

`project` 可填项目目录或 `Xeno.toml`，省略时用当前目录。命令拒绝单个源文件。只查找根目录下的 `tests/*.xeno`，按路径排序，忽略其他扩展名和子目录中的文件。测试目录和匹配的源码文件禁止符号链接。没有匹配项时返回失败。

[用 Xeno 重建的工具链](bootstrap-project-tests.md)也提供 `test`。它的进度与证明摘要写入标准错误，按完整内存快照验证和执行。

## 测试两个库和一段字节切片

从仓库根目录执行。这个例子创建两个[库项目](project-libraries.md)，让 `calc` 依赖 `units`。第一个测试调用两个库的公开函数。第二个把计算结果写到报文中间的两个字节，再读回并检查相邻字节。需要已备好的种子依赖和 Z3，最后两条命令分别需要 Node.js 和 Linux x86-64。

```sh
(
set -eu
cargo build --release --offline --locked
xeno="${CARGO_TARGET_DIR:-$PWD/target}/release/xeno"
demo=$(mktemp -d)
"$xeno" init --lib "$demo/units"
"$xeno" init --lib "$demo/calc"
"$xeno" add units --path ../units --project "$demo/calc"
cd "$demo/calc"
cat >src/lib.xeno <<'XENO'
pub fn next() -> i64
    ensures result == 43;
{
    return units::answer() + 1;
}
XENO
mkdir tests
cat >tests/calc.xeno <<'XENO'
fn main() {
    assert calc::next() == units::answer() + 1;
    return;
}
XENO
cat >tests/packet.xeno <<'XENO'
fn main() -> i64
    ensures result == 43;
{
    let mut packet = [u8(31); 4];
    bytes::store_u16_be(&mut packet[1..], u16(calc::next()));
    assert packet[0] == u8(31) && packet[3] == u8(31);
    return i64(bytes::load_u16_be(&packet[1..]));
}
XENO
"$xeno" test --locked --offline
"$xeno" test . --verified --locked
"$xeno" test Xeno.toml --total --locked --offline
"$xeno" test --jit --total --locked
"$xeno" test --native --total --locked
)
```

每次命令在标准输出写出 `43`，在标准错误逐项报告测试结果，最后写出 `2 passed`。实测总正确性验证分别用了 8 和 73 次查询。第二个测试的后置条件与 `assert` 一样，在普通运行中也会检查。将 `tests/packet.xeno` 的预期值改成 `44`，再次运行 `test --total` 会在第 2 行第 20 列报告反例，两项测试都不会执行。

## 哪些代码会被测试

| 项目入口 | 每个测试能访问的项目声明 | 应用入口的处理 |
| --- | --- | --- |
| 只有 `src/main.xeno` | 清单中直接依赖的公开声明 | 解析项目时读取应用源码，测试不编译、验证或运行应用入口 |
| 只有 `src/lib.xeno` | 还可用根包名访问库的公开声明 | 测试各自提供 `main` |
| 同时有两个入口 | 与纯库项目相同 | 选择 `src/lib.xeno`。用 `xeno check`、`xeno verify` 或 `xeno run` 单独处理应用 |

测试文件之间互不可见，可以重复使用同名辅助函数。测试同样遵守包的可见性规则，不能绕过 `pub` 或直接调用只在传递依赖里的函数。把应用中需要独立测试的逻辑移到库中时，注意应用入口本身仍遵循[原来的导入规则](packages.md)。

所有测试共享根项目的一次依赖解析和[同一份锁](packages.md#锁文件)。修改测试文件不需要更新锁。默认解析可能生成或更新锁，`--locked` 要求锁已存在且匹配。`--offline` 始终生效。项目的清单、依赖与测试源码读入后留在内存里，验证与执行用同一份受检 IR。读取期间需避免外部程序改写文件，详见[并发边界](project-deps.md#文件和并发边界)。

## 执行和证明范围

- 默认使用解释器。`--jit` 通过 [Node.js 的 V8 Liftoff](wasm.md) 运行。`--native` 用开发后端生成临时 ELF，要求临时目录允许执行。两个选项互斥，所选引擎不可用会报错。
- 三种引擎都能调用库中 `pub extern "C" fn` 的 Xeno 定义。包可见性、C 签名、符号重名、借用和契约照常检查。`--jit` 与 `--native` 仍拒绝测试文件自身声明的 C 导出。所有测试引擎和验证器都拒绝 C 导入，即使从未调用。参见[带切片的双入口示例](bootstrap-project-tests.md#测试库里的-c-导出)。
- `test --total` 可证明这些定义在 Xeno 调用下的契约和终止性。C 调用约定、指针有效性和外部调用者仍在证明范围之外。实际的 C 调用请用 [`xeno build --emit obj` 生成对象或 `xeno build --release` 链接应用](native.md)，这些构建参数不能传给 `test`。
- 每项测试的标准输入为空。`fn main() -> i64` 的返回值像 `xeno run` 一样写到标准输出，非零整数也可通过。用 `assert` 或契约表达失败条件。标准错误保留测试路径、源码位置与结果，自动化脚本应检查命令退出状态。
- 所有文件先通过前端检查、所选验证和执行引擎的 ABI 检查，再按顺序执行。任何检查或证明失败都会在运行第一项之前退出。生成目标代码或执行时遇到第一处失败就停止，已执行的测试可能已有输出。失败退出码为 1，只有全部通过才打印通过总数并返回 0。
- `--verified` 检查[部分正确性](verification.md)。`--total` 还检查[终止性](termination.md)，两者同时指定以 `--total` 为准。范围包括所选库、依赖和各自测试中未调用的函数。反例、求解器失败和不支持的操作都会阻止运行。需要证明时避免 `io::println` 等 I/O。证明限于受检 IR，通用后端、运行时和执行引擎仍受信任，命令不提供[机器码证书](certificates.md)。
- 每个文件单独编译其测试程序和所用的依赖图。全部程序准备好后才开始执行，内存占用随文件数和依赖图增长。命令不缓存测试结果，也不写项目的 `.xeno/` 目录。普通执行和部分正确性检查都没有测试运行时限。

## 复验与架构复查

```sh
cargo test --offline --locked --test project_tests --test project --test project_driver \
    --test project_deps --test project_libraries --test cli --test driver \
    --test total_cli --test fast --test wasm
```

[命令行集成测试](../tests/project_tests.rs)覆盖空目录、独立入口、可见性、检查失败、未调用函数的反例、终止性、缺失 JIT、原生临时文件、C 导入与导出和跨包陷阱位置。

在 Linux x86-64 上，另用[离线多包样例](../examples/offline)的临时副本组合三种入口布局、三种执行引擎和四种验证参数，共 36 次运行。含空格和中文的三个文件按相同顺序输出 `14`、`1`、`2`，原锁逐字节不变。故意让 `math::abs` 违反前置条件时，三个引擎都定位到 `std/math.xeno:22:16`。在首次启动真实 Z3 时改写根库、路径依赖和后续测试并删除锁，当前运行仍使用读入的内容，下一次 `--locked` 则拒绝运行。

按 improve-codebase-architecture 复查后，[项目模块](../src/project/test.rs)负责选择测试可见的库和解释源码偏移。Rust 调用者可用 `Entry::PreferLibrary.resolve` 选择与命令行相同的入口，再用 `Project::tests` 读取测试快照。[测试命令](../src/cli/test.rs)把每个快照、受检程序和证明摘要保存在一起，复用 `verify` 的证明流程和 `run` 的解释器与 JIT。临时 ELF 的运行时字节偏移也交给同一个 `ProjectTest::render` 还原源码位置。

独立复查发现，Wasm 正常返回后会清除故障位置。现在 [JIT](../src/backends/jit/mod.rs) 把入口偏移传给宿主打印返回值，显式 I/O 沿用指令位置。Linux 上把输出重定向到 `/dev/full`，三个引擎都把自动打印失败定位到测试的 `main`，把显式打印失败定位到 `io::println`。跨平台路径分隔符只在测试断言中统一。

`694300b` 复查时发现，末项测试声明未使用的 C 导入会使首项先运行再报错。[测试命令](../src/cli/test.rs)现在逐项预检[执行引擎的 ABI 约束](../src/backends/mod.rs)，末项被拒绝时不再出现首项输出。`ProjectTest::compile` 先检查整张图，再把测试入口之前的库导出标记为内部调用。C 导入、测试入口和源码位置均保留。普通应用、库构建和独立 Wasm 输出不走这一步。
