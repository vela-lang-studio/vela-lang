"""Compare two locked loaders against the same input and exact expected bytes."""

import resource
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def frame(text):
    data = text.encode()
    return len(data).to_bytes(2, "little") + data


def fixture(count):
    names = [f"p{i:03}" for i in range(count - 1)] + ["answer"]
    lock = "format = 1\n"
    files = []
    expected = f"#!xeno-project-v1\n{count}\n"
    for name in names:
        root = name == "answer"
        origin = "." if root else f"path:{name}"
        directory = "." if root else f"./{name}"
        entry = "main" if root else "lib"
        source = "fn main() -> i64 { return 42; }" if root else "pub fn value() -> i64 { return 42; }"
        deps = names[:-1] if root else []
        identity = f'name = "{name}"\nversion = "1.0.0"\n'
        manifest = f"[package]\n{identity}\n[dependencies]\n" + "".join(
            f'{key} = {{ path = "{key}", version = "^1.0" }}\n' for key in deps
        )
        children = ", ".join(f'"{dep}"' for dep in deps)
        lock += f'\n[[package]]\n{identity}source = "{origin}"\ndependencies = [{children}]\n'
        files.append(
            frame(f"{directory}/Xeno.toml") + frame(manifest)
            + frame(f"{directory}/src/{entry}.xeno") + frame(source)
        )
        edges = "".join(f" {i}" for i in range(len(deps)))
        expected += f"{name} {len(source)} {len(deps)}{edges}\n{source}\n"
    data = frame(".") + frame("./Xeno.lock") + frame(lock) + b"".join(reversed(files))
    return data, expected.encode()


def cpu_ms():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return (usage.ru_utime + usage.ru_stime) * 1000


def compare(count, pair):
    data, expected = fixture(count)
    times = [[], []]
    with tempfile.TemporaryFile() as stream:
        stream.write(data)
        for trial in range(32):
            for index in (trial % 2, 1 - trial % 2):
                stream.seek(0)
                start_cpu = cpu_ms()
                start = time.perf_counter_ns()
                run = subprocess.run(
                    [pair[index]], env={"PATH": "/nonexistent"}, stdin=stream,
                    capture_output=True, check=True, timeout=30,
                )
                wall = (time.perf_counter_ns() - start) / 1e6
                cpu = cpu_ms() - start_cpu
                if run.stdout != expected:
                    raise ValueError(f"{pair[index]} produced a different bundle at {count} packages")
                if trial:
                    times[index].append((wall, cpu))
    for program, samples in zip(pair, times):
        wall, cpu = zip(*samples)
        print(count, program.name, *(f"{v:.3f}" for v in (
            statistics.median(wall), min(wall), max(wall), statistics.median(cpu)
        )), flush=True)


if __name__ == "__main__":
    before, after = (Path(arg).resolve() for arg in sys.argv[1:])
    print("packages executable wall_ms wall_min wall_max cpu_ms")
    for size in (1, 8, 32, 128, 384):
        compare(size, [before, after])
