# 用自举工具链测试 Xeno 项目

[项目层](../bootstrap/project/tests.xeno)将每个 `tests/*.xeno` 文件作为一个独立应用。每个文件声明自己的 `fn main()`。对库、应用及双入口工程的选择与[项目测试](project-tests.md)一致。测试返回整数会打印该值，断言失败或运行时陷阱会中止执行。

## 三种执行方式

在仓库根目录使用[多包工具链](bootstrap-toolchain.md)。已有工具可导出 `X` 指向其绝对路径。以下命令只在临时副本添加测试，三次运行都应在标准输出打印 `42`，在标准错误显示测试路径和 `1 passed`。

```sh
set -eu
d=$(mktemp -d)
if [ -z "${X:-}" ]; then
    X="$d/xeno"
    scripts/bootstrap-toolchain.sh -o "$X"
fi
cp -R examples/offline "$d/demo"
mkdir "$d/demo/tests"
cat > "$d/demo/tests/sum.xeno" <<'XENO'
fn main() -> i64
    ensures result == 42;
{
    return scale::twice() + units::base();
}
XENO
"$X" test "$d/demo" --locked --offline
"$X" test "$d/demo" --locked --native --verified
"$X" test "$d/demo" --locked --jit --total
```

参数可以是项目目录或 `Xeno.toml`，省略时使用当前目录。`--native` 和 `--jit` 互斥，后者可用 `--node` 指定绝对路径。`--verified` 检查部分正确性，`--total` 另检查终止性。二者同时给出时采用总正确性，`--solver` 可指定 Z3 路径。两种证明都覆盖每个测试帧内的可见库和依赖，包括没有被调用的函数。证明只涉及受检 IR。程序、引擎及外部工具仍需可信，机器码证书请单独使用[证书入口](bootstrap-toolchain.md#从源码到可复验的机器码)。

## 一次读取，逐个成帧

[测试命令](../bootstrap/cli/toolchain/test.xeno)在目录锁内选择根库或应用，首次创建 `Xeno.lock` 和加载测试时沿用同一选择。`--locked` 拒绝缺锁。读取结束后先释放锁，再调用求解器或运行用户程序。项目层复用[锁定加载器](bootstrap-project.md)核对清单、锁、直接依赖和已锁定的来源摘要。它先按文件名字节升序读取测试目录的直接成员，排除无文件名的 `.xeno` 和其他扩展名。缺少目录或没有测试会报错。目录无法读取、文件不是普通文件、符号链接和无效 UTF-8 也会报错。

- 只有应用时，测试入口取代应用入口，可引用直接依赖。应用源码不进入测试帧。
- 含根库时，测试额外看到根库的公开声明。存在应用入口不影响选择根库。根库传递依赖的私有关系不变。
- 合成入口包先尝试 `xeno_test`。若与已加载的包重名，追加下划线直到不重名。所有测试共享同一份依赖和根库快照。第一项测试改写磁盘上的库或后续测试源，下一次加载才会读到改动。

`project_test_count`、`project_test_library` 和 `project_test_path` 分别提供测试数、是否包含根库和第几项测试的完整路径区间。`project_test_base` 表示测试文件起始的源码字节偏移，计入每个前置模块后的一个分隔字节。`project_test_bundle` 按下标重新构造普通应用帧，复用[标准模块输入](bootstrap-modules.md)的可见性检查。检查与执行均从同一计划取帧。

## 预检与执行

[解释器测试夹具](../tests/bootstrap_project_tests/run.xeno)先对每个帧调用 `check_test`。所有帧通过后才从第一项起调用 `run_test`。各项都没有命令行参数，标准输入直接返回 EOF。运行时重新编译已保存的帧，避免长期持有每项测试的解释器指令。该预检不证明断言、终止性或宿主行为。

[原生批处理](../bootstrap/cli/toolchain/test_native.xeno)先将每个测试编译为应用目标文件，再用[自举链接器](bootstrap-linker.md)分别静态链接。驱动在报告当前测试路径后，才向 `driver_stage_binary` 传递该测试的源码帧。映像按顺序拼接并记录各自的偏移。全部链接成功后，用 `driver_test_binary` 取出指定程序，使用[宿主映像接口](process-images.md)逐项执行。驱动不落盘，内存开销包含全部映像。

[JIT](bootstrap-jit.md)在预检时保留各个 Wasm 模块与入口，逐个启动独立引擎。三个引擎的测试均无参数，标准输入为空。

每项在检查、运行和成功时报告路径。全部预检和请求的证明通过后才执行首项，运行失败后不再启动余下项目。测试的输出按原始字节收集，进度与证明摘要写入标准错误。失败时既有的 `#error` 诊断仍可能出现在标准输出，调用者必须检查退出状态。子程序的文件写入等外部副作用不能回滚。

## 测试库里的 C 导出

接上例，保留 `src/main.xeno`，在同一项目添加库入口。三种引擎都按 Xeno 的切片规则调用 `invoice`，无需加载 C 库。测试在已有锁上打印 `42`，每次检查 19 项证明义务。将 `X` 换成种子编译器的绝对路径可以执行相同命令。

```sh
cat > "$d/demo/src/lib.xeno" <<'XENO'
pub extern "C" fn invoice(#[ptr_len] bytes: &[u8]) -> i64
    requires bytes.len() == 1;
    ensures result == 28 + i64(bytes[0]);
{
    return scale::twice() + i64(bytes[0]);
}
XENO
cat > "$d/demo/tests/sum.xeno" <<'XENO'
fn main() -> i64
    ensures result == 42;
{
    let bytes = [u8(units::base()); 1];
    return answer::invoice(&bytes[..]);
}
XENO
"$X" test "$d/demo" --locked --total
"$X" test "$d/demo" --locked --total --native
"$X" test "$d/demo" --locked --total --jit
```

测试遵守直接依赖和公开声明的可见性。所有引擎都拒绝 C 导入，未使用的声明也会阻止启动。原生和 JIT 测试还拒绝在 `tests/*.xeno` 中声明 C 导出。需要真实 C 调用者时，另做[原生互调](bootstrap-libraries.md)测试。这里的证明覆盖受检的 Xeno 函数体和借用，C 入口适配、外部指针、链接及实际机器码仍需分别验证。

## 复验与范围

在 Linux x86-64 的仓库根目录执行以下命令。构建与临时目录沿用当前环境。跨代测试依赖可用的 C 编译器和 GNU binutils。

```sh
cargo test --release --locked --offline --test bootstrap_project_tests --test bootstrap_project_native
CC=clang cargo test --release --locked --offline --test bootstrap_project_tests both_second
cargo test --locked --offline --test selfhost -- toolchain::project_tests::
```

[项目夹具](../tests/bootstrap_project_tests.rs)覆盖 13 项，包括在两条二代路径上加载[离线项目](../examples/offline)，检查依赖源码被修改时的摘要错误。它还复现了后续测试编译失败时首项不得执行，以及首项改写文件后当次执行保持原快照。[原生夹具](../tests/bootstrap_project_native.rs)另有 3 项，检验导入与导出诊断的优先级和源码字节位置，并将两个实际链接结果写到独立临时目录执行，核对输出字节和项目文件。[统一命令回归](../tests/selfhost/toolchain/project_tests.rs)检查三种引擎、失败位置、输出顺序、首次建锁和同一快照的证明与执行。

按 `improve-codebase-architecture` 复查 `694300b`，测试入口沿用同一项目快照。原生复用[目标文件](../bootstrap/backends/x86_64/object.xeno)的声明检查和链接流程，先报告重复的 C 符号，再检查测试文件自身的导出。[Wasm 测试入口](../bootstrap/backends/wasm/library.xeno)只允许库中的 C 定义参与内部调用，模块仍只暴露测试入口和必要的诊断全局。普通 `run --jit` 和 `build --emit wasm` 继续拒绝 C ABI。验证器仍从原快照生成并重放查询，未调用函数的类型错误、错误后置条件及缺失的终止度量都有负例。

在 Linux x86-64 上，种子、直接自举、GCC 和 Clang 优化的工具各运行 55 条命令。三个引擎在双入口三包项目里调用标量、[可写切片](../examples/ffi/wire.xeno)和[按值结构体](../examples/ffi/header.xeno)定义，分别输出 `42`、`1799` 和 `42`。对应测试帧分别检查 10、128 和 157 项义务。四套工具均拒绝未授权导入、重名符号和非法签名，锁保持不变。另有[四包升级后的测试](bootstrap-readiness.md#兼容性与下一步)。
