# 自举验证器中的序列、结构体和写入范围

这一步覆盖 [V02、V08、V09a、V09b、V09d、V10 和 V16](requirements.md)。验证器用 Xeno 从受检源程序生成 QF_AUFBV 查询，依赖外部 Z3。它支持文本、向量、定长数组、共享与独占借用、切片、按值结构体及 `modifies`。本页的证据涉及源程序契约，不覆盖分配器、资源耗尽或通用机器码实现。

## 独立重放

按[自举验证器的构建步骤](bootstrap-verification.md#复验)生成 `$work/verify` 后，在项目根目录复验这四个示例。运行前在新建的临时目录中设置 `work`，以下重定向会覆盖同名输出。

```sh
set -eu
for example in drain text_bytes returned write_range; do
    bootstrap/verification/check.sh "$work/verify" --total < "examples/verified/$example.xeno"
done
src=examples/verified/write_range.xeno
"$work/verify" --total < "$src" > "$work/ranges.smt2"
z3 -t:5000 -T:30 "$work/ranges.smt2" > "$work/ranges.answers"
sort "$work/ranges.answers" | uniq -c
"$work/verify" --total --check "$work/ranges.answers" < "$src"
```

报文示例实测返回 4 条 `sat`，表示四个函数的前置条件都可以满足。另有 88 条 `unsat`，表示各项反例查询无解。仅计数不验证这些响应的顺序和含义。日常验证应使用进程脚本，它以同一份输入快照运行查询、求解和逐项检查。遇到反例、未知、超时、求解器报错或不完整响应都必须失败。

把清空范围扩大到报文尾部，或删去递归前的弹出操作，两项都应失败。

```sh
sed 's/2, 4);/2, 5);/' "$src" > "$work/expanded.xeno"
sed '/let last = vec::pop(xs);/d' examples/verified/drain.xeno > "$work/stalled.xeno"
for example in expanded stalled; do
    if bootstrap/verification/check.sh "$work/verify" --total < "$work/$example.xeno"; then
        exit 1
    fi
done
```

在当前示例上，前者报告字节 683 的断言反例，后者报告字节 142 的递归度量反例。字节偏移随源码编辑变化。

## 文本和向量

[序列验证](../bootstrap/verification/sequences.xeno)与种子共享[UTF-8 模型](../src/verification/utf8.smt2)。它对所有合法字符串保留原字节，检查文本访问的负下标和上界。对长度为 1 的任意文本要求首字节等于 255，会在入口得到不一致诊断。只有使用文本的程序才附加这个模型。

[向量](../bootstrap/verification/vectors.xeno)支持八种定宽整数，按元素位宽读取。构造、移动、返回、共享和独占借用都沿用前端的所有权检查。追加要证明长度不溢出，弹出要证明非空，读写要证明下标有效。独占调用先保存 `old` 与度量，再用独立的新向量替代原值，调用者只能使用公开后置。后置表达式还要对任意合法输出按次序检查求值安全。

架构复查定位了两处影响证明的状态更新。短路的右侧可以弹出元素，跳过该表达式的路径必须保留入口状态。循环中的向量可能仅通过条件、内层循环或独占调用写入，归纳入口须同时考虑这些路径。现在独占操作先解析到原绑定，供调用、循环与短路汇合共同使用。修改元素保留长度，追加和弹出可改变长度。机器码证书继续显式拒绝序列，源级验证不覆盖分配器和内存实现。

[回归](../tests/bootstrap_verify/sequences.rs)覆盖嵌套短路、循环后续迭代、八种元素和缺少长度保证的后置。[递归清空](../examples/verified/drain.xeno)、[逐字节读取](../examples/verified/text_bytes.xeno)和[返回向量](../examples/verified/returned.xeno)分别通过 24、27、10 条总正确性查询。删掉清空函数的弹出操作会在递归调用处给出度量未下降的反例。脚本根据 SMT 逻辑核对 `scalar obligations` 或 `sequence obligations` 摘要。

## 受限向量写入

自举验证器检查[写入范围](write-ranges.md)。前端从同一入口处理边界的类型和纯度，[证明层](../bootstrap/verification/ranges.xeno)再检查边界表达式可求值且满足 `0 <= first <= stop <= len`。两端的值在函数入口保存。受限向量只能在可写区间执行 `set`，也不能执行 `push` 或 `pop`。普通生成目标选用[擦除回调](../bootstrap/ir/erase_ranges.xeno)，无需在运行时保存这些值。

调用和循环归纳都保留受限向量的长度以及半开区间之外的元素。区间内取任意值，调用者还可使用已验证的公开后置。向独占参数转交时，证明被调者允许的写入集合是本次获准写入集合的子集。空集合总是满足包含关系。受限向量不能转交给没有范围的独占向量形参。即使显式限制了写入范围，`ensures` 自身的求值安全仍要对任意合法输出检查。

架构复查把[向量长度与一元读函数](../bootstrap/verification/elements.xeno)分开。下标界限只依赖长度，连续改写 40 个元素后查询长度无需穿过全部更新。归纳入口按绑定合并写入效果，每个可能被写入的向量只引入一个新读函数，每次具体写入仍须履行义务。

[独立测试](../tests/bootstrap_verify/ranges.rs)穷举长度为 3 的向量上 10 个合法区间，各试 3 个写入下标和 10 个转交区间。真实 Z3 对 130 种情况的结果都与具体下标集合一致。[报文清空](../examples/verified/write_range.xeno)实测通过 92 条总正确性查询，把清空范围扩大到结束标记会触发断言反例。

另对标准库的六个向量字节序写入函数，使用任意合法偏移和任意范围外下标检查长度与该处元素均保持。实际查询数包含测试入口、包装函数以及库中被调用的函数。16 位小端与大端各 42 条，32 位各 78 条，64 位各 154 条。可用下面的包装重放。

```sh
for width in 2 4 8; do
    for order in le be; do
        ty=u$((width * 8))
        bootstrap/verification/check.sh "$work/verify" --total <<EOF
fn main(){return;}
fn encode(data:&mut Vec<i64>, at:i64, v:$ty, i:i64)
    requires 0<=at && at<=vec::len(data)-$width;
    requires 0<=i && i<vec::len(data);
    requires i<at || i>=at+$width;
    ensures vec::len(data)==old(vec::len(data));
    ensures vec::get(data,i)==old(vec::get(data,i));
{bytes::write_${ty}_$order(data,at,v);return;}
EOF
    done
done
```

## 证明边界

向量与文本的安全依赖受检前端的借用、移动和类型判定。向量长度采用非负的 64 位有符号数，逻辑容量没有分配器和主机地址空间模型。验证器不检查外部 C 导入和文件或进程操作的行为，此类程序会被拒绝。[复询](bootstrap-verification.md#复询失败的义务)先恢复标量输入。机器码路径仍按[独立证书](bootstrap-certificates.md)的子集执行。

## 定长数组与切片

自举验证器用[固定长度的元素读函数](../bootstrap/verification/arrays.xeno)表示定长数组。数组和向量都以元素下标寻址，使用元素的实际位宽。数组按值传递和返回，更新副本会生成新读函数，原值仍可读取。重复初始化只求值一次，包括长度为 65,536 的字节数组。读写都检查完整的 64 位下标，左侧检查先于赋值右侧的求值。

[切片](../bootstrap/verification/slices.xeno)保留元素类型和固定长度。先检查起点与终点的有序性和源长度，再检查从向量借出的窗口总大小不超过 64 KiB。读操作把相对下标加到起点，写回按同一位置变换访问调用后的元素。转交独占切片时，先把下级的写入范围平移到本级下标，再证明包含关系。下级没有 `modifies` 条款时，可改整个借出窗口，包括长度为零的情况。

架构复查发现形参占用的机器字数可能多于形参个数。验证器从已检查的签名读取形参数量，不依赖宿主的栈布局。[写入分析](../bootstrap/verification/effects.xeno)保留每个独占实参的原绑定和已经求值的窗口起点。端点即使包含弹出操作也只求值一次。循环头在通过受限形参写向量时保留长度，去掉写入范围后就不能沿用这个事实。

[数组和切片回归](../tests/bootstrap_verify/aggregates.rs)包含动态窗口、独占转交、后续迭代和短路更新。[紧凑报文](../examples/verified/packed_frame.xeno)与[向量窗口](../examples/verified/vector_window.xeno)分别通过 419 和 144 条总正确性查询。可以把整个[字节序标准库](../std/bytes.xeno)作为纯 Xeno 库独立验证。

```sh
{
    printf '#!xeno-library-v1\n1\nwire %s 0\n' "$(wc -c < std/bytes.xeno)"
    cat std/bytes.xeno
    printf '\n'
} | bootstrap/verification/check.sh "$work/verify" --total
```

实测 24 个函数产生 24 条可满足入口和 1,314 条未发现反例的查询。把小端 64 位写函数最后一次写入改成固定零，会在后置条件处失败。这些结论针对源程序中的元素和索引。外部传入的指针、内存布局、分配和真实读写指令仍需要其他证据。

## 按值结构体和嵌套字段

[字段模型](../bootstrap/verification/records.xeno)使用前端检查过的偏移量，为嵌套结构体和数组划分互不重叠的逻辑区间。整数取对应位宽的低位，数组在自己的区间内以元素序号寻址。副本有独立的字段读函数，整体替换、分支赋值和按下标更新都保留区间以外的字段。读取不观察填充字节。验证不涉及 C 内存布局、字节序或实际写入的机器指令。

架构复查发现仅保留借出时的局部变量无法定位数组字段。现在[独占借用](../bootstrap/verification/effects.xeno)同时保存字段区间与已求值的窗口起点。调用返回时，先把结果写回窗口，再把整个字段放回原结构体。进入循环归纳时，只要循环有可能改写某个字段，就对整个结构体取任意同类型值。此时若需要依赖其他字段的值，应在不变式中写明。

[回归测试](../tests/bootstrap_verify/aggregates.rs)覆盖跨包结构体、嵌套赋值、整数位宽、初始化顺序、按值复制、动态借用和 64 KiB 数组字段的最后一项。把[报文](../examples/verified/packet.xeno)中的目标端口误改为来源端口会得到后置反例。若允许观察下标与写入下标相同，就无法证明该位置的元素保持。

重放全部源程序示例可运行以下命令。

```sh
set -eu
for src in examples/verified/*.xeno; do
    printf '%s ' "$src"
    bootstrap/verification/check.sh "$work/verify" --total < "$src"
done
```

本次以真实 Z3 跑通这 16 份源程序的 1,696 条查询。其中[计数器](../examples/verified/counter.xeno)、[报文](../examples/verified/packet.xeno)和[内联字段](../examples/verified/inline_frame.xeno)分别为 34、22、98 条。含结构体的摘要也使用 `sequence obligations`，表示验证器使用了元素读函数。独立的[机器码证书](bootstrap-certificates.md)示例位于 `proof/examples`，其验证子集仍拒绝结构体和数组。


### 与执行结果对照

在 97 份独立输入上对照种子 `verify --total`、自举总正确性验证和种子 `run`。包含空写入范围、恢复原值、下级切片的区间平移、两个独占参数的转交、循环条件内的调用和结构体副本。两种验证器的通过与拒绝结果一致，33 份通过的输入都执行成功。另有 8 份能执行但违反写入范围的输入，两种验证器都拒绝。普通执行不检查 `modifies`。[保留的回归](../tests/bootstrap_verify/aggregates.rs)覆盖这些情况中的代表性正反例。这次对照不能排除其它输入中的错误。
