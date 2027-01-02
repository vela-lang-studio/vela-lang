# 靠近证书语句上限时的 Lean 复核成本

种子和自举工具仍给每次 Lean 检查 **30 秒**。超过时限仍然失败。这次优化减少了[证明模型](../proof/Compiler.lean)的重复工作，覆盖 [V03、V09、V10](requirements.md)。普通原生程序的执行路径没有变化。

## 为什么改

在 `db537a1` 的调试回归中，[两个分支合用语句上限](../tests/certificate_state.rs)的自动证书曾在重放时超时。独立再试仍有两次超时，也有一次用 26.87 秒通过。相同程序的发布回归通过。只靠重试不能稳定复核。

- 定宽整数窄化在 `Narrow.bounds` 中一次证明位宽上界。`Narrow.inRange` 用同一组模运算处理有符号扩展和无符号截断。指令宽度为正的结论供两处指令序列证明复用。定义和定理仍在每份证书里检查。
- `instructionBytes[…]` 将对象中的十进制字节以逆序遍历、头插的方式建成原序 `List Nat`。每个字节都必须在 0 至 255 之间。Lean 无需给每个数字单独推导 `OfNat` 实例。空表、全部 256 种可能值、重复值和 256 越界见[复验用例](../tests/certificate.rs)。该语法只负责构造数据，不能跳过 `object_correct`。
- [种子](../src/backends/certified_amd64/mod.rs)和[自举实现](../bootstrap/verification/certificate/theorem.xeno)使用同一语法。新旧版本导出的 Lean 源文件字节不同。[独立核对脚本](../scripts/check-certificates.py)从这两种形式读取指令值，与目标及链接后的函数逐字节比对。审阅需包括这段数字到列表的转换和原有[可信基](certificates.md#支持范围与可信基)。

## 实测

在 Linux x86-64、Intel Core i5-14490F、Lean 4.19.0 上，使用 `db537a1` 和 `c59c675` 种子对同一程序实际签发的证明文件，按[六轮记录](../benchmarks/results/lean-replay.csv)交替重放。只有此处的独立计时不设截止时间，以便记录长尾。用时不含编译、Z3 和链接。机器有其他并发作业，样本只代表这一份输入。

| 中位数或范围 | 原版 | 本次 |
| --- | ---: | ---: |
| 重放耗时，秒 | 29.005 | 23.195 |
| 最短至最长，秒 | 21.62 至 31.47 | 19.26 至 27.85 |
| 用户态 CPU 时间，秒 | 43.440 | 35.765 |
| 峰值常驻内存，KiB | 1,483,708 | 1,428,400 |
| 超过 30 秒的独立样本 | 1 / 6 | 0 / 6 |

重放耗时中位数下降 20.0%，用户态 CPU 时间下降 17.7%。第二轮新版比旧版慢 0.17 秒。两份证书均记录 **4,344 字节**相同指令，指令 SHA-256 为 `004a4e64d9693975ee5170fde39e6c84a358a72301e0c4bbc6dc141bb04245d9`。每次都报告相同的五个定理和公理依赖，错误流为空。证明文件从 142,112 增至 144,522 字节。

另外在原有命令行时限内实测两种输入。`consume` 的左右分支有 125、126 条赋值，共 256 条语句，种子在 20.44 秒内完成。自举版将循环不变式计入动作总数，在重放前拒绝，不发布文件。`shared` 从左分支少写一条赋值，两端都能接受。种子用时 22.60 秒，自举工具 21.27 秒，所得目标和 Lean 文件分别完全相同。这是单次端到端耗时，计数差异仍在。

## 重现

将 `OLD`、`NEW` 设为两版种子的绝对路径，`BOOT` 指向和 `NEW` 同一提交的自举工具。使用可用的 Lean 和 Z3，`TMPDIR` 设为 iSCSI 私有临时目录。负载过高时命令行可能在发布前超时，应保留失败结果。已有两份完整证书时也可直接运行最后一段。

```sh
set -eu
d=$(mktemp -d "${TMPDIR:?}/lean-replay.XXXXXXXX")
python3 -B - "$d" <<'PY'
from pathlib import Path
import sys
for name, count in (("consume", 125), ("shared", 124)):
    (Path(sys.argv[1]) / (name + ".xeno")).write_text(f'''pub extern "C" fn consume(n: i64) -> i64
        requires n>=0;
        ensures result==0;
    {{
        let mut left=n;
        while left>0 invariant left>=0; decreases left; {{
            if left<10 {{ {"left=left;"*count} }} else {{ {"left=left;"*126} }}
            left=left-1;
        }}
        return left;
    }}''')
PY
"$OLD" build "$d/consume.xeno" --emit certified-obj --emit-lean "$d/previous.lean" -o "$d/previous.o"
"$NEW" build "$d/consume.xeno" --emit certified-obj --emit-lean "$d/current.lean" -o "$d/current.o"
cmp "$d/previous.o" "$d/current.o"
"$NEW" build "$d/shared.xeno" --emit certified-obj --emit-lean "$d/seed.lean" -o "$d/seed.o"
"$BOOT" build "$d/shared.xeno" --emit certified-obj --emit-lean "$d/boot.lean" -o "$d/boot.o"
cmp "$d/seed.lean" "$d/boot.lean"
cmp "$d/seed.o" "$d/boot.o"
```

独立重放需要 GNU time。保留每轮的证明报告和错误流并逐一比对。

```sh
set -eu
cd "$d"
echo 'round,variant,wall,user,sys,maxrss' > recheck.csv
i=0
for order in 'previous current' 'current previous' 'current previous' 'previous current' 'previous current' 'current previous'; do
    i=$((i+1))
    for name in $order; do
        /usr/bin/time -f "$i,$name,%e,%U,%S,%M" -a -o recheck.csv \
            lean -DwarningAsError=true --stdin < "$name.lean" > "$i-$name.out" 2> "$i-$name.err"
        test ! -s "$i-$name.err"
        test "$(wc -l < "$i-$name.out")" -eq 5
        cmp "$i-$name.out" 1-previous.out
    done
done
cat recheck.csv
```
