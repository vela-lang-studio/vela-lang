"""Exercise the public interpreter after its host closes standard descriptors."""

import ctypes
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def probe(directory, build):
    library = directory / "host.so"
    source = r"""
mod linked_image;

pub extern "C" fn check_embedded_image() -> bool {
    let image = linked_image::guest();
    let mut out = Vec::new();
    let runner = xeno::compile(linked_image::RUNNER).unwrap();
    runner.run(&mut image.as_slice(), &mut out).is_ok() && out == b"\xff-1\n0\n"
}
"""
    subprocess.run(
        [
            os.environ.get("RUSTC", "rustc"), "--edition=2024", "--crate-type=dylib",
            "-Funsafe_code", "-L", f"dependency={build / 'deps'}",
            "--extern", f"xeno={build / 'libxeno.rlib'}", "-o", library, "-",
        ],
        input=source.encode(), cwd=Path(__file__).parent, check=True,
    )
    # Resolve the exported C-ABI function without unsafe symbol attributes.
    exports = subprocess.check_output(["nm", "-D", "--defined-only", library], text=True)
    (name,) = [row.split()[-1] for row in exports.splitlines() if "check_embedded_image" in row]
    check = getattr(ctypes.CDLL(str(library)), name)
    check.restype = ctypes.c_bool
    check.argtypes = []
    for mask in range(8):
        saved = {fd: os.dup(fd) for fd in range(3) if mask & (1 << fd)}
        try:
            for fd in saved:
                os.close(fd)
            ok = check()
        finally:
            for fd, original in saved.items():
                os.dup2(original, fd)
                os.close(original)
        if not ok:
            raise RuntimeError(f"image execution failed after closing {list(saved)}")


with tempfile.TemporaryDirectory() as work:
    probe(Path(work), Path(sys.argv[1]).resolve())
