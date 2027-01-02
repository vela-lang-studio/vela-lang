# 自举编译器的序列契约

[单文件 C11 编译器](bootstrap.md)和 [Linux x86-64 直接 ELF 编译器](bootstrap-native.md)共用 [Xeno 前端](../bootstrap/frontend)。两者都能编译 [drain](../examples/verified/drain.xeno)、[text_bytes](../examples/verified/text_bytes.xeno) 和 [returned](../examples/verified/returned.xeno)，各程序正常返回并输出 `42` 和换行。

## 运行规则

`requires`、`ensures`、`invariant` 和 `decreases` 允许四种只读调用，保留[定宽整数](bootstrap-widths.md)的转换和运算。长度、索引和读取的元素均为 `i64`。文本按 UTF-8 字节计数，包含内嵌零字节。

| 序列 | 长度 | 按索引读取 |
| --- | --- | --- |
| `Vec<i64>` 的调用借用 | `vec::len(xs)` | `vec::get(xs, i)` |
| `str` | `text::len(s)` | `text::byte(s, i)` |

- 前置条件在进入函数时检查，后置条件在所有正常返回路径汇合后检查。循环不变量在每次计算循环条件之前检查，包含退出前的最后一次。谓词为假或实际读取越界时，程序以状态 1 退出并报告从零开始的源码字节偏移。
- `&&` 和 `||` 在运行时短路。每个分支仍经过静态检查，禁止用户函数、分配、修改和 I/O 调用。普通代码和 `assert` 保留各自的调用规则。
- 函数和循环的 `decreases` 检查类型、作用域、借用和移动，执行时跳过。两个单文件发射器支持[后置条件的入口值](bootstrap-old.md)，不检查度量是否递减。[统一自举工具链](bootstrap-toolchain.md)另含[序列验证与终止性检查](bootstrap-sequences.md)和受限的[机器码证明](bootstrap-certificates.md)。[种子验证器](heap-proof.md)可独立对照。

## 借用与返回值

所有者可在前置条件里写 `vec::len(&xs)`。借用参数可在前后置条件里直接读取。传入独占借用会保持独占直至这次调用的全部参数求值完毕。例如对 `xs: &mut Vec<i64>`，`vec::get(xs, vec::len(xs) - 1)` 会发生冲突。写成 `vec::get(&xs, vec::len(&xs) - 1)` 可在两处共享读取，调用前仍要保证非空。

返回路径先保存结果，再清理局部所有者及按值传入的向量。后置条件不能借用这些按值参数。返回向量可以在后置条件中通过 `&result` 共享读取，禁止按值使用或写成 `&mut result`。C 发射器取 `returned` 的地址，[直接 ELF 发射器](../bootstrap/backends/x86_64)取栈帧内返回槽的地址。读取不会转移所有权。返回的文本可直接作为 `result` 使用。

前端按每个局部绑定记录本轮首次在确定写入前的读取位置，以及本轮是否已经确定写入。两个分支都能继续执行时，任一分支发生移动就可能失去所有权，只有两个分支都写入才算确定写入。需要旧值的向量必须在每一条回到循环头的路径上可用。若每轮都先重新赋值，可以在本轮末尾移走它。内层循环可能执行零次，它的写入不能保证外层已重新初始化。移动冲突定位到读取处，显式借用定位到 `&`。

## 复验

```sh
CC=gcc cargo test --locked --test bootstrap
CC=clang cargo test --locked --test bootstrap
```

[集成测试](../tests/bootstrap.rs)用两个第二代编译器分别生成程序。每种格式仅编译一次动态输入样例，遍历长度、下标各 −1 至 9 和三种内容修改方式，共 363 组输入。手算预期核对返回值或失败原因，种子解释器逐例核对输出、状态、错误原因和偏移。每条路径上有 66 次正常返回、99 次前置条件失败、77 次不变量失败、7 次后置条件失败、63 次向量越界和 51 次文本越界。静态负例也对照种子的偏移，包括借用冲突、跨轮次失效、非法调用、参数类型和返回值作用域。

另做了一次生成式抽样。组合向量形参类型、读取方式、索引和契约种类得到 1,125 份源码，再按循环条件、规范、初始所有权、分支、循环尾及退出后读取组合 6,072 份源码。两个发射器的接受与拒绝结果、拒绝位置都与种子一致。更新错误定位后又用 4,200 个双向量循环和 792 个序列契约与种子对照，两条路径分别接受 207 和 304 例，其余拒绝位置一致。该抽样不保证所有多重错误的诊断顺序一致。

## 从旧二代升级

保留旧二代 ELF 和新版完整自举源码时，直接执行 `./old < new.xeno > upgraded`，成功后设置执行权限。C 路径还需要用宿主 C 编译器编译产出的源码。下面从 Git 历史还原一次对照，种子只建立旧版和新版的第一代。初始生成完整原生编译器源码需要 Python 和 GNU binutils。升级时，过渡代使用旧编译器携带的固定运行时。当新版改变运行时时，从下一次重建开始比较连续两代和独立对照。生成 C 的规则若有变化，过渡源码也可能不同。两条路径都用重建产物再编一代来验证固定点。

```sh
set -eu
old=eda196d
new=771c698
cc=${CC:-gcc}
work=$(mktemp -d)
cargo build --locked --bin xeno --target-dir "$work/seed"
for rev in "$old" "$new"; do
    mkdir "$work/$rev"
    git archive "$rev" bootstrap scripts/bootstrap-native-source.py src/fast/runtime.S src/native/runtime.h |
        tar -x -C "$work/$rev"
    "$work/$rev/scripts/bootstrap-native-source.py" > "$work/$rev.vela"
    "$work/seed/debug/xeno" build "$work/$rev.vela" -o "$work/$rev-stage1"
    "$work/seed/debug/xeno" build "$work/$rev/bootstrap/velac.vela" --release -o "$work/$rev-c1"
done
git archive "$new" examples/verified | tar -x -C "$work"
cd "$work"
rm -r -- ./seed
for rev in "$old" "$new"; do
    PATH=/nonexistent "./$rev-stage1" < "$rev.vela" > "$rev-stage2"
    chmod +x "$rev-stage2"
    PATH=/nonexistent "./$rev-c1" < "$rev/bootstrap/velac.vela" > "$rev.c"
    "$cc" -std=c11 -O3 -I"$rev/src/native" -x c - -o "$rev-c2" < "$rev.c"
done
PATH=/nonexistent "./$old-stage2" < "$new.vela" > upgraded
chmod +x upgraded
PATH=/nonexistent ./upgraded < "$new.vela" > rebuilt
chmod +x rebuilt
PATH=/nonexistent ./rebuilt < "$new.vela" > again
cmp rebuilt again
cmp rebuilt "$new-stage2"
PATH=/nonexistent "./$old-c2" < "$new/bootstrap/velac.vela" > upgraded.c
"$cc" -std=c11 -O3 -I"$new/src/native" -x c - -o upgraded-c < upgraded.c
PATH=/nonexistent ./upgraded-c < "$new/bootstrap/velac.vela" > rebuilt.c
"$cc" -std=c11 -O3 -I"$new/src/native" -x c - -o rebuilt-c < rebuilt.c
PATH=/nonexistent ./rebuilt-c < "$new/bootstrap/velac.vela" > again.c
cmp rebuilt.c again.c
cmp rebuilt.c "$new.c"
cmp rebuilt-c "$new-c2"
wc -c upgraded rebuilt upgraded.c rebuilt.c upgraded-c rebuilt-c
sha256sum upgraded rebuilt upgraded.c rebuilt.c upgraded-c rebuilt-c
printf '42\n' > expected
for name in drain returned text_bytes; do
    PATH=/nonexistent ./upgraded < "examples/verified/$name.vela" > sample
    chmod +x sample
    PATH=/nonexistent ./sample > actual
    cmp expected actual
    PATH=/nonexistent ./upgraded-c < "examples/verified/$name.vela" > sample.c
    "$cc" -std=c11 -O3 -I"$new/src/native" -x c - -o sample-c < sample.c
    PATH=/nonexistent ./sample-c > actual
    cmp expected actual
done
```

在 Linux x86-64、Rust 1.99.1、GNU binutils 2.46 上，以 `eda196d` 为旧版升级到 `771c698`，两条路径各自与独立重建结果逐字节相同。固定点比较也覆盖第二代和第三代。GCC 和 Clang 生成的 C 路径编译器都能交叉重建同一直接 ELF。工具链变化时以当次比较为准。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 64,174 | `ad111f57d5c4380573690ef47a75abeba368688c8e1474ab142bb15c66d72f97` |
| 生成的 C 源码 | 184,485 | `658ecad5e4d5647b521f0dca2eebcd1549d1d502c9c6f9ead375511fbf86adc1` |
| GCC 15.2.0 编译的 C 发射器 | 67,320 | `907ca07fa82046a993ac65c1d0fdd59903e8ab32bde42baed3642d2a16483802` |
| Clang 21.1.8 编译的 C 发射器 | 71,240 | `30cfc733004a1afc34099daefea14c35594d505a27b1108633b1c029cfd2d4a4` |

原生运行时、C 运行时和宿主工具的信任边界沿用两种自举路径的约定。进程发生陷阱时直接退出，不能依赖逐帧释放。固定点及跨实现对照仍可能遗漏各代共有的缺陷。
