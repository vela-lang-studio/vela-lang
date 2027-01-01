"""Smoke tests exercise the benchmark and both real toolchains."""
import json
import pathlib
import subprocess
import sys
import unittest


class BenchTests(unittest.TestCase):
    def invoke(self, *args):
        script = pathlib.Path(__file__).with_name("bench.py")
        out = subprocess.run(
            [sys.executable, script, "--samples", "1", "--warmups", "0", *args],
            check=True, capture_output=True, text=True,
        )
        return json.loads(out.stdout)

    def test_builds_check_each_result_on_two_inputs(self):
        data = self.invoke("compile", "--sizes", "4")
        samples = data["results"]["4"]
        for language in ("vela", "rust"):
            self.assertGreater(samples[language]["check_ms"][0], 0)
            self.assertGreater(samples[language]["build_ms"][0], 0)
            self.assertEqual(samples[language]["outputs"], [23, 65])


if __name__ == "__main__":
    unittest.main()
