# 自举验证器怎样报告反例

[自举验证器](bootstrap-verification.md)在证明义务失败后，可以向 Z3 复询参数和越界位置。它按声明顺序报告整数、布尔值、结构体字段、定长数组，以及文本、向量和切片的长度与内容前缀。**参数值是违反该义务的候选输入。** 循环归纳状态或满足契约的调用结果可能无法由实际运行达到。

## 重放一个反例

在 Linux x86-64 的仓库根目录执行。将 `X` 设为已有[自举工具](bootstrap-toolchain.md)的绝对路径，`TMPDIR` 指向 iSCSI 上的私有临时目录。需要 Python 3 和 Z3。以下命令用同一份源码生成初始查询与复询，分别调用 Z3，并核对退出状态和错误流。

```sh
set -eu
d=$(mktemp -d "${TMPDIR:?}/witness.XXXXXXXX")
scripts/bootstrap-native-source.py --verify > "$d/verify.xeno"
"${X:?}" build "$d/verify.xeno" -o "$d/verify"
cat > "$d/input.xeno" <<'XENO'
struct Sample { values:[i16;2] }
struct Frame { kind:u8, sample:Sample }
fn check(f:Frame)
    requires f.kind==u8(7);
    requires f.sample.values[0]==i16(-3);
    requires f.sample.values[1]==i16(42);
{
    let mut copy=f;
    copy.sample.values[1]=i16(9);
    assert copy.sample.values[1]==f.sample.values[1];
    return;
}
fn main(){return;}
XENO
"$d/verify" --total < "$d/input.xeno" > "$d/all.smt2"
z3 -t:5000 -T:30 "$d/all.smt2" > "$d/answers" 2> "$d/errors"
test ! -s "$d/errors"
"$d/verify" --total --inspect "$d/answers" < "$d/input.xeno" > "$d/replay.smt2"
z3 -t:5000 -T:30 "$d/replay.smt2" > "$d/model" 2> "$d/errors"
test ! -s "$d/errors"
status=0
"$d/verify" --total --diagnose "$d/answers" "$d/model" < "$d/input.xeno" > "$d/result" || status=$?
test "$status" = 1
grep -F 'check(f.kind=7, f.sample.values[0]=-3, f.sample.values[1]=42)' "$d/result"
```

副本修改为 9，入口参数仍为 42。正常使用只需执行 `"$X" verify "$d/input.xeno" --total --solver "$(command -v z3)"`。预期拒绝并给出同样的候选值。传入旧响应文件无法证明它们来自该程序，单独重放须妥善保管原始输入和求解器输出。

## 复询范围与检查

- [种子](../src/verification/records.rs)和[自举实现](../bootstrap/verification/witness.xeno)都让同一函数的所有按值结构体和定长数组合用 64 个标量名额。仅当确有额外字段或元素时，末尾显示 `... (additional fields or elements omitted)`。后续普通标量仍显示。此限额只控制反例大小，证明义务仍覆盖完整输入。
- 自举的每个形参占用一个符号。结构体使用从根开始累加的已检查字节偏移，忽略填充。数组字段以该偏移加元素下标作为键。顶层数组直接以下标为键。[字段提取](../bootstrap/verification/records.xeno)读取所需位宽，结构体映射的单元宽 64 位，顶层数组的单元与元素等宽。动态序列的复询单独计数。访问失败时可以复询现场的下标和长度。
- [复询](../bootstrap/verification/replay.xeno)只重放到首个失败的检查。前缀响应逐字节一致后，[解码器](../bootstrap/verification/model.xeno)核对每个项的表达式、顺序、位宽、数字和终止符。完整消费回复后才能输出参数。它仍信任 Z3 返回的数值，未自行证明数值满足约束。前置矛盾不读取模型。
- [命令入口](../bootstrap/cli/toolchain/verify.xeno)与[进程脚本](../bootstrap/verification/check.sh)保留单次 5 秒和进程 30 秒的预算。未知、超时、未支持的操作、求解器非零退出、非空错误流或坏模型均失败。复询只能解释失败。验证构建失败时不发布产物。

## 越界时的下标和长度

[下标检查](../bootstrap/verification/witness.xeno)保留失败义务中 `bvult` 的两个操作数。诊断末尾的 `[index=…, length=…]` 表示这个模型在访问处的下标和长度。文本按 UTF-8 字节计数，向量、切片和定长数组按元素计数。切片下标相对于切片起点。开窗范围无效、向量弹空、写入权限或算术检查失败有各自的义务，不附加这两个值。

沿用上面的 `$d/verify`，可以独立复验写入例子。形参 `i` 为 3，实际下标为 2。向量先追加两项再弹出一项，写入时长度为 1。

```sh
cat > "$d/write.xeno" <<'XENO'
fn main(){return;}
fn set(i:i64) requires i==3; {
    let mut xs=vec::new(u16);
    vec::push(&mut xs,u16(7));
    vec::push(&mut xs,u16(8));
    let last=vec::pop(&mut xs);
    vec::set(&mut xs,i-1,last);
    return;
}
XENO
status=0
bootstrap/verification/check.sh "$d/verify" --total < "$d/write.xeno" > "$d/rejected" || status=$?
test "$status" = 1
grep -F 'set(i=3) [index=2, length=1]' "$d/rejected"
cargo test --offline --locked --test bootstrap_verify witness::indexed_counterexamples_use_the_first_failing_access -- --exact
```

只有消费首个失败响应的下标检查才能记录这两个符号。后续语句和循环归纳假设不会覆盖它们。复询沿用同一份输入和已有义务，已经请求的相同符号只读取一次。解码要求长度非负，且下标为负或不小于长度。它只能发现部分不一致，其他数值仍依赖求解器。候选状态可能源自循环不变式或调用契约，不能据此断言程序实际执行到该位置。

以 `32b14a4` 为基线，32 份正例和 6 份反例的首轮 `--total` SMT 逐字节一致。Z3 5.5.0 重放正例得到 72 个 `sat` 和 1,799 个 `unsat`，均符合义务。反例覆盖下标表达式弹出元素、长度作下标、UTF-8 和最小 `i64`、切片、结构体数组字段写入及向量写入。Linux x86-64 上连续三代开发工具和 GCC 15.2、Clang 21.1.8 优化工具都重建出相同的开发 ELF。五份工具在 `verify`、`verify --total`、`build --verified` 与 `build --total` 下共 120 次拒绝反例，访问值与种子一致，原有输出文件未变。

按 improve-codebase-architecture 复查后，四处下标检查共用同一个入口，继续用原来的算术义务和假设处理。独立复查发现，直接把形参当作下标时，重复读取一个符号会让伪造回复同时给出两个不同值。复用已读值后，每个直接符号只请求一次。`9c719ba` 进一步保留文本来源。若直接访问文本形参，复询沿用该形参的入口长度，首轮证明仍然生成访问时的长度定义。专项回归还核对首错、未知与超时，并确认前缀不符、项次或位宽错误、负长度及界内下标都会使回复失效。

## 动态序列的入口值

每个文本、整数向量和切片形参各请求一次长度和下标 0 到 3 的值。所有回复都要通过格式与位宽检查，只显示长度以内的元素。空序列只显示长度。序列长度超过 4 时，后面的元素仍参与证明，诊断只给出前四项。这个上限与按值结构体、定长数组共用的 64 项上限相互独立。

```xeno
fn main(){return;}
fn take(xs:&mut Vec<i16>, i:i64)
    requires vec::len(xs)==2;
    requires vec::get(xs,0)==i16(-32768);
    requires vec::get(xs,1)==i16(42);
    requires i==1;
{
    let last=vec::pop(xs);
    let bad=vec::get(xs,i);
    return;
}
```

上述程序的候选值是 `take(len(xs)=2, xs[0]=-32768, xs[1]=42, i=1) [index=1, length=1]`。弹出元素后，入口值保持原样，访问处的长度为 1。[回归测试](../tests/bootstrap_verify/witness.rs)还覆盖了形参混排、空输入、首个未显示元素、切片上界及损坏的模型。运行时要为编译和临时目录设置[独立缓存](testing.md)。

```sh
cargo test --offline --locked --test bootstrap_verify witness::sequence_counterexamples_show_the_original_input -- --exact
cargo test --offline --locked --test selfhost -- the_first_failed_obligation_reports_arguments_and_inconsistent_replay_fails_closed
```

[序列模型](../bootstrap/verification/sequences.xeno)与复询共用文本长度表达式。文本通过 `text_byte` 读取逻辑字节，候选数值须在 0 到 255 之间。长度非负，切片还须满足 65,536 字节上限。向量的逻辑长度可以达到 `i64` 最大值，不表示实际分配了这些元素。诊断依赖求解器给出与约束一致的数值，不会从有限前缀重建整个字符串或验证所有 UTF-8 序列。

按 improve-codebase-architecture 复查，标量、固定字段和序列元素共用表达式生成与数值解码。输出名称和内容仅在解码后生成。一个符号若同时代表入口长度、下标和访问长度，复询和解码都只消费一项。已独立复核空文本与隐藏元素、入口和现场长度不同、零长向量直接以长度作下标、混合参数次序及伪造回复。

在同一基线复验 32 份正例和 12 份反例，首轮 `--total` SMT 均逐字节相同。重新构建的三代开发工具与两份优化工具再次重建相同的开发 ELF。五份工具在四种模式下共 240 次拒绝反例，保留原有输出文件。对第三代与两份优化工具又分别注入八类异常复询回复，24 次都拒绝发布。前缀、位宽、长度、遗漏、附加项和界内下标引发坏模型诊断。非零退出或错误流引发求解器执行失败。每次都核对了原有的 5 秒与 30 秒预算。另把 `take` 放在离线项目依赖包中，种子、第三代和两份优化工具都在锁定模式下报告相同的入口与现场值，未改写锁文件。

另生成 160 份单文件程序，跨八种整数、向量按值或共享或独占三种形态、共享与独占切片，以及 0、1、4、5 四种长度。把每个前缀元素固定为有符号最小值或无符号最大值，再以长度作为下标读取。160 份首轮 SMT 均与 `32b14a4` 相同，复询结果与种子和手算值一致。合流到 `9c719ba` 后，直接版、GCC 版、Clang 版分别在这 160 份输入上再次对照种子和手算值，全部一致。下面用两个已构建工具复验诊断。在上文的私有目录中，将 `SEED` 和 `X` 分别设为种子和自举工具的绝对路径。

```sh
python3 - "$d" "${SEED:?}" "${X:?}" <<'PYTHON'
from itertools import product
from pathlib import Path
import subprocess, sys

file = Path(sys.argv[1]) / "case.xeno"
forms = ["Vec<T>", "&Vec<T>", "&mut Vec<T>", "&[T]", "&mut [T]"]
for bits, sign, form, n in product([8,16,32,64], "iu", forms, [0,1,4,5]):
    ty = sign + str(bits)
    v = -(1 << (bits - 1)) if sign == "i" else (1 << bits) - 1
    literal = "~u64(0)" if ty == "u64" else f"{ty}({v})"
    arg = "&xs" if form == "Vec<T>" else "xs"
    size = f"vec::len({arg})" if "Vec" in form else "xs.len()"
    def read(i):
        return f"vec::get({arg},{i})" if "Vec" in form else f"xs[{i}]"
    pre = " ".join(f"requires {read(i)}=={literal};" for i in range(min(n,4)))
    file.write_text(f"fn main(){{return;}} fn probe(flag:bool,xs:{form.replace('T',ty)},i:i64)"
                    f" requires flag && i=={n} && {size}=={n}; {pre}"
                    f" {{let bad={read('i')};return;}}")
    items = "".join(f", xs[{i}]={v}" for i in range(min(n,4)))
    expected = f"probe(flag=true, len(xs)={n}{items}, i={n}) [index={n}, length={n}]"
    for tool in sys.argv[2:]:
        out = subprocess.run([tool,"verify",file,"--total"], capture_output=True, text=True)
        assert out.returncode == 1 and expected in out.stdout + out.stderr, (form,ty,n,out)
PYTHON
```

## 验收与架构复查

[专项回归](../tests/bootstrap_verify/witness.rs)用真实 Z3 对照手算值、Rust 种子和独立自举验证器。它覆盖前置函数改变符号编号、填充和嵌套、符号扩展、数组副本、跨参数限额、65,536 个元素及损坏的复询响应。按[测试约定](testing.md)设置私有缓存与临时目录后执行。

```sh
cargo test --offline --locked --test bootstrap_verify witness::self_hosted_counterexamples -- --exact
cargo test --offline --locked --test bootstrap_verify --test arrays --test records
cargo test --offline --locked --test selfhost -- solver_checks_a_complete_snapshot_before_any_verified_output_is_published
```

以 `353ad9f` 为修改前基线，在 Linux x86-64 和 Z3 5.5.0 上逐字节比较了 `examples/verified` 与 `proof/examples` 各 16 份源程序，以及 3 份含固定形状参数的失败样本。35 份初始 `--total` SMT 均一致。32 份正例的 1,871 个响应逐项通过检查，其中 72 个 `sat`、1,799 个 `unsat`。这里只比较源程序义务。机器码证书与 Lean 证明的检查范围保持原样。

对同一份七包项目使用独立空缓存，连续三代开发构建的 ELF 相同。第三代分别用 GCC 15.2 和 Clang 21.1.8 优化构建工具，再由这两份工具各自重建相同的开发 ELF。五份工具分别用普通验证、总正确性验证和总正确性构建拒绝三份反例，候选值一致。相应正例的成功查询与旧验证器一致。另测了深度 64 的嵌套字段和离线项目依赖包里的数组字段副本。第三代与两份优化工具都和种子报告相同的参数值。

未约束的值可以有多个解。用 17 条声明逐层复制两个子结构体，得到 65,536 个标量字段。种子和自举验证器都按同一顺序列出前 64 项，显示后续布尔参数和省略标志。唯一受约束的字段都是 `-3`，其余 63 项在种子的位向量编码下为 `0`，在自举的映射编码下为 `-3`。两组值都满足前置条件。回归只对已确定的数值要求精确相等。

按 improve-codebase-architecture 复查后，证明与复询共用标量字段表达式，复询的生成和解码使用同一条受限遍历。这样在调整字段布局或展示上限时，只需修改一处映射或计数规则。独立复查还覆盖八种整数边界和嵌套数组截断。上述工作推进 [V09b、V09d 和 V10](requirements.md) 的反例诊断与自举验证，仍依赖前端、证明义务生成、SMT 编码、求解器及响应解析。验证器本身、任意机器码、外部 C 行为和资源耗尽仍在此项证据范围之外。

在 `1b43506` 另做了跨工具复测。一个结构体含 `u32` 标签和两个相同类型的内层记录，每个记录包含 `i8` 和定长数组。它后面另有一个三元素数组、布尔值和有符号整数。以契约固定每个值，再用恒假断言触发失败。数组长度取 1、4、5、10、23、28、29、30、31、32、46，共覆盖八种整数。汇总为 64 个字段与元素时不显示省略号，66 项以上按上限截断，两种情况下仍报告最后两个普通参数。种子与直接自举、GCC、Clang 三种工具分别执行 `verify --total` 和 `build --verified`，88 次均得到指定的字段顺序和数值，未创建构建产物。
