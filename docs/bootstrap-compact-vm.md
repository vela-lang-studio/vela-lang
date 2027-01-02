# 让自举解释器执行七包编译器

在 Linux x86-64 上，`45928d9` 的[统一工具](bootstrap-toolchain.md)能编译自己。用同一工具解释执行七包项目的 `--help` 时，程序在执行前就报 `#error byte 1516953 interpreter program limit exceeded`。把这条命令加进[七包重建测试](../tests/selfhost/toolchain.rs)后，先确认该失败，再在 `8863c58` 修正字面量存储。开发 ELF 和经 GCC、Clang 优化的三款工具均通过。每款工具还能解释运行编译器，编出一个可运行的小程序。

## 从已有工具复验

在仓库根目录用当前版本的 `X`。`X` 应指向统一自举工具的绝对路径，`TMPDIR` 和缓存路径沿用[工程约定](requirements.md)。下面的原生路径无需 Rust、C 编译器或 JIT。

```sh
set -eu
d=$(mktemp -d "$TMPDIR/xeno-vm.XXXXXXXX")
invoke() { env -i PATH=/nonexistent TMPDIR="$d" "$X" "$@"; }
invoke bootstrap -o "$d/project"
invoke --help > "$d/help"
invoke run "$d/project" --locked --offline -- --help > "$d/interpreted"
cmp "$d/help" "$d/interpreted"
invoke run "$d/project" --locked --offline -- --version

printf 'fn main()->i64{return 42;}\n' > "$d/small.xeno"
invoke build "$d/small.xeno" -o "$d/direct"
invoke run "$d/project" --locked --offline -- build "$d/small.xeno" -o "$d/nested"
cmp "$d/direct" "$d/nested"
"$d/nested"
```

`8863c58` 的三款工具的帮助输出各为 1,420 字节，版本均为 `xeno 0.1.0`。三份嵌套编译产物与直接产物逐字节相同，大小为 6,207 字节，SHA-256 为 `287b590b248c2330550b72eb41b8eee195606e31d54aef911a775c9421ee60c9`，运行输出 42。三款工具直接重建七包也得到同一份 1,634,304 字节的开发 ELF。

合流后在 `db537a1` 同时复验三个工具。加入最终映像复验和保留符号命令后，帮助输出为 1,509 字节。三个工具各自直接与解释执行的输出逐字节一致。嵌套编译的应用仍为上述摘要，实跑都输出 `42`。

## 容量和执行预算

[字面量指令](../bootstrap/backends/interpreter/builtins.xeno)的两个操作数分别保存原始字节数 `n` 和内联单元数 `(n + 7) / 8`。每个单元从低位起存入最多八个字节。空串不占内联单元。[执行器](../bootstrap/backends/interpreter/execute.xeno)按单元数跳过载荷，字符串值仍指向指令之后的首个单元。`text::len`、`text::byte` 和输出都按字节工作。右移后用 `& 255` 去掉符号扩展，范围检查排除末尾填充。

临时观察器在 `emit_literal` 记录每个字面量的两个长度，在 `end_program` 记录 `vec::len(out)`。观察器与受测项目分开构建。对同一份输入按旧布局推算的占用等于实测总单元数加字节数再减载荷单元数。旧实现会提前拒绝超限输入，表中的推算值仅用于归因。

| 受测七包源码 | 字面量个数 | 原始字节 | 载荷单元 | 旧布局推算总单元 | 新布局实测总单元 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `45928d9` | 5,363 | 368,471 | 48,995 | 1,086,478 | 767,002 |
| `8863c58` | 5,361 | 368,403 | 48,985 | 1,086,773 | 767,355 |

[程序容量检查](../bootstrap/backends/interpreter/program.xeno)统一覆盖函数表、指令、参数、数组项和字面量。上限仍为 1,048,576 个 `i64`，新项目余 281,221 个单元。这里统计解释器的程序向量，前端临时存储与进程峰值另计。堆、帧、寄存器、批量工作和指令预算见[解释器资源边界](bootstrap-interpreter.md#资源边界)。

- [解释器测试](../tests/bootstrap_interpreter.rs)接受 1 MiB 的文本，8 MiB 载荷本身就占满程序预算，连同函数表和指令会在字节 3 被拒绝。空串、整八字节、含零字节和跨单元 UTF-8 的读写及越界位置与种子对照。[二代测试](../tests/bootstrap_interpreter_stages.rs)也覆盖第八字节高位为 1 的文本。
- 手工用 105,000 条 `assert true;` 触发程序容量拒绝，用循环打印 8,192 字节文本触发工作量拒绝。修改前后退出状态均为 1，标准输出连同失败位置逐字节一致。文本输出仍在写入前按完整字节数扣费。
- 直接工具解释七包后再执行 `tree examples/offline --locked --offline` 和 `run examples/offline --locked --offline` 均成功，后者输出 42。相同方式嵌套 `check examples/offline --locked --offline` 仍触发 `interpreter instruction limit exceeded`。这里耗尽的是运行中的一百万条指令预算。未验证在解释器里再次编译整套七包的可行性。

## 复查

本轮 `improve-codebase-architecture` 将容量判定留在解释器程序模块，将存储和读取规则留在字面量实现。执行循环只消费写入时记录的单元数。共享前端、类型表、客体 ABI、验证器和其他后端均未改动。后续若需支持更大的嵌套任务，应单独测量客体指令开销并保持现有限额。

```sh
cargo test --release --locked --offline --test bootstrap_interpreter --test bootstrap_interpreter_stages --test packaging
CC=clang cargo test --release --locked --offline --test bootstrap_interpreter_stages
cargo test --release --locked --offline --test selfhost a_locked_multi_package_toolchain_rebuilds_its_sources_and_itself
```
