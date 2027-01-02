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

    def test_optimized_executables_use_each_seed_at_runtime(self):
        data = self.invoke("run", "--scale", "1")
        for case in ("recurrence", "gcd", "vector"):
            rows = data["results"][case]
            for language in ("vela", "rust"):
                row = rows[language]
                self.assertEqual(len(row["execute_ms"]), 1)
                self.assertEqual(len(row["release_ms"]), 1)
                self.assertNotEqual(*row["outputs"])
            self.assertEqual(rows["vela"]["outputs"], rows["rust"]["outputs"])

    def test_incremental_graph_edits_and_restoration_change_the_observed_program(self):
        result = self.invoke("project", "--size", "3")["results"]
        for lang in ("vela", "rust"):
            self.assertEqual(result[lang]["outputs"], [42, 42, 44, 42])
            for stage in ("cold", "unchanged", "edit", "restore"):
                self.assertEqual(len(result[lang][stage + "_ms"]), 1)

    def test_stage_timings_are_separate_from_process_totals(self):
        row = self.invoke("stages", "--sizes", "4")["results"]["4"]
        for stage in ("read", "check", "elf", "wasm", "c"):
            self.assertEqual(len(row[stage + "_ms"]), 1)
            self.assertGreater(row["median_ms"][stage], 0)

    def test_packed_vectors_use_the_byte_stream_for_every_storage_width(self):
        script = pathlib.Path(__file__).with_name("packed_vectors.py")
        result = subprocess.run(
            [sys.executable, "-B", script, "--elements", "519", "--rounds", "1"],
            capture_output=True, text=True, check=True,
        )
        data = json.loads(result.stdout)
        answers = [sum((i + x) & 255 for i in range(519)) for x in (17, 59)]
        for width in (8, 16, 32, 64):
            case = data["runs"][f"u{width}"]
            self.assertEqual(case["outputs"], answers)
            self.assertEqual(case["payload_bytes"], 519 * width // 8)
            for name in ("direct", "release", "rust_opt"):
                self.assertEqual(len(case["results"][name]["execute_ms"]), 12)

    def test_each_seed_occurs_in_both_measurement_orders(self):
        data = self.invoke("--samples", "4", "run", "--scale", "1")
        pairs = {(sample["seed"],sample["first"]) for sample in data["order"]}
        self.assertEqual(pairs,{(seed,lang) for seed in (17,59) for lang in ("rust","vela")})


if __name__ == "__main__":
    unittest.main()
