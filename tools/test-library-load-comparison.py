"""Deterministic checks for the load comparator. No Dashtext installation required."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("load", Path(__file__).with_name("test-library-load.py"))
load = importlib.util.module_from_spec(spec)
spec.loader.exec_module(load)


class ComparisonTests(unittest.TestCase):
    def test_must_exceed_both_thresholds(self):
        self.assertFalse(load.regressed(1, 6, 30, 5))
        self.assertFalse(load.regressed(100, 130, 30, 5))
        self.assertTrue(load.regressed(100, 130.01, 30, 5))
        self.assertFalse(load.regressed(1.15, 1.25, 0, 0.1))
        self.assertTrue(load.regressed(0, 0.01, 0, 0))

    def test_interleaved_pairs_and_median(self):
        order = []
        runners = {name: lambda *args, name=name, **kwargs: order.append(name)
                   for name in ("baseline", "current")}
        # One slow first sample should not skew the median.
        with patch.object(load.time, "perf_counter", side_effect=[0, 1] + [0, 0.002] * 47):
            result = load.measure(runners)
        self.assertEqual(order[:4], ["baseline", "current", "current", "baseline"])
        self.assertEqual(result["baseline"]["counter"], 2)
        self.assertEqual(result["baseline"], result["current"])

    def test_warning_and_opt_in_failure_write_report(self):
        result = {"baseline": {"all": 10}, "current": {"all": 16}}
        with tempfile.TemporaryDirectory() as tmp, patch.object(load, "exercise", return_value=result):
            report = Path(tmp) / "report.json"
            args = ["candidate", "--baseline", "old", "--json", str(report)]
            with contextlib.redirect_stdout(io.StringIO()) as output:
                self.assertEqual(load.main(args), 0)
                self.assertIn("::warning::", output.getvalue())
                self.assertEqual(load.main(args + ["--tolerance-percent", "0"]), 1)
                self.assertIn("::error::", output.getvalue())
                self.assertEqual(json.loads(report.read_text()), {"10000": result, "100000": result})
                self.assertEqual(load.main(args + ["--tolerance-percent", "0", "--floor-ms", "6"]), 0)

    def test_invalid_options(self):
        for options in (["--tolerance-percent", "0"], ["--floor-ms", "5"], ["--sizes", "0"],
                        ["--baseline", "old", "--tolerance-percent", "nan"],
                        ["--baseline", "old", "--floor-ms", "-1"]):
            with self.subTest(options=options), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    load.main(["candidate", *options])
                self.assertEqual(error.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
