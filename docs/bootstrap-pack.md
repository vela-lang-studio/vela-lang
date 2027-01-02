# 从分包源码逐代重建

[驱动](bootstrap-driver.md)的 `pack` 从当前工作目录读取 Xeno 仓库。它按[目标清单](../bootstrap/targets)组装源码，内嵌标准库。每代都重新读取磁盘上的文件。离线项目构建不需要这条命令。要编译由多个后端库共同组成的命令行，请用[多包自举](bootstrap-toolchain.md)。

## 复验

在 Linux x86-64 仓库根目录运行。初次打包需 Python 3.9 以上和 GNU binutils。脚本默认从 Cargo 构建种子，也可用 `XENO` 指向已有种子。最后一项终止性检查需要 Z3。临时目录须支持执行文件与[独占发布](host.md)。

```sh
scripts/bootstrap-driver.sh
```

[脚本](../scripts/bootstrap-driver.sh)移除种子副本后，清空各代编译进程的环境，指定不存在的命令搜索路径。它从第一代开始重新打包并重建三次，核对每代源码和二至四代驱动，遍历目标清单，分别构建流式原生编译器、C11 发射器、[独立解释器](bootstrap-interpreter.md)、[Wasm 后端](bootstrap-wasm.md)、[验证器](bootstrap-verification.md)和[证书工具](bootstrap-certificates.md)。宿主负责启动进程、对照参考输入、比较结果和求解。脚本用新生成的锁构建[离线示例](../examples/offline)，再验证终止性示例。

已有第二代驱动时，可以单独执行以下步骤。`DRIVER` 指向该驱动，`-o` 必须指定不存在的文件。

```sh
set -eu
work=$(mktemp -d)
env -i PATH=/nonexistent "$DRIVER" pack --driver -o "$work/compiler.xeno"
env -i PATH=/nonexistent "$DRIVER" build "$work/compiler.xeno" -o "$work/next"
cmp "$DRIVER" "$work/next"
env -i PATH=/nonexistent "$work/next" pack --verify -o "$work/check.xeno"
env -i PATH=/nonexistent "$work/next" build "$work/check.xeno" -o "$work/check"
bootstrap/verification/check.sh "$work/check" --total < examples/verified/termination.xeno
```

`cmp` 假设驱动与工作区对应同一份编译器源码。跨版本升级先比较新版的后两代。以本次修改前的 `cc1b851` 为入口，旧二代编译新版后，从磁盘连续重建至第五代。二至五代与直接用新版种子得到的二代都是 285,893 字节，SHA-256 为 `580e434ef90efc717a58492dbf8b11f6452d4cc8b360ae9157a9aa51780e8f00`。这是该版本的实验记录，后续源码变化会改变摘要。

## 清单与信任边界

- `pack` 默认目标为 `native`。`--driver`、`--c`、`--verify` 等选项对应 `bootstrap/targets/` 内同名清单。目标名由小写字母开头，可含小写字母、数字与下划线。目标按行列出相对 `bootstrap/` 的 `.xeno` 文件或 `sources`。后者只列相对于自身目录的源码，禁止再嵌套清单。清单接受 LF、CRLF 或省略最后一个换行，禁止空行和路径回退。
- [打包器](../bootstrap/pack/modules.xeno)逐字节保留 UTF-8 源码，为每个文件追加一个 LF。它按[标准库清单](../bootstrap/libraries)生成名称和正文查找表。[字符串编码](../bootstrap/pack/libraries.xeno)对双引号、反斜线、制表、回车、换行和零字节转义。[模型清单](../bootstrap/models)按行指定目标、函数名和仓库相对路径。[模型打包](../bootstrap/pack/proofs.xeno)只为 `certificate` 装入五份 Lean 模型，只为 `verify` 装入 UTF-8 约束。实际验证仍要独立运行 Lean。
- `native` 和 `driver` 需要[固定运行时](../src/backends/x86_64/runtime.S)。首次[宿主打包](../scripts/bootstrap-native-source.py)汇编、链接、提取指令和符号偏移。后续 Xeno [打包运行时](../bootstrap/pack/runtime.xeno)时使用[自有汇编器](runtime-assembler.md)，重新读取实际汇编源码并计算镜像和入口。改动支持的指令后可由现有驱动继续重建。首次启动工具、汇编器与运行时仍在可信基内，固定点不能证明编译器正确。
- [分包测试](../tests/packaging.rs)核对清单覆盖和重复选择。[跨代测试](../tests/selfhost.rs)改变标准库字节、增加临时目标、修改运行时并移动后续入口并注入非法路径与分隔符。Xeno 输出必须与独立宿主参考相同，失败时不得留下输出或改写已有文件。
