"""Opt-in offline continuation test. Requires installed Laya and the prepared local cache."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

BIN = Path(__file__).resolve().parents[2] / "target/debug/codeparity"


def pages(root, arguments):
    calls = [dict(id=0, method="initialize", params={})]
    for index, args in enumerate(arguments, 1):
        calls.append(dict(id=index, method="tools/call", params=dict(name="review_repository", arguments=args)))
    result = subprocess.run([BIN, "mcp", "--root", root, "--limit", "2",
                             "--offline", "--device", "cpu", "--progress", "off"],
                            input="".join(json.dumps(dict(jsonrpc="2.0", **c))+"\n" for c in calls),
                            capture_output=True, check=True, text=True, timeout=120)
    responses = [json.loads(line)["result"] for line in result.stdout.splitlines()[1:]]
    return [r["structuredContent"]["analysis"] for r in responses]


class Continuation(unittest.TestCase):
    def test_cli_accumulates_and_rechecks_only_edited_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for i in range(4):
                (root / f"case{i}.py").write_text(
                    f'def threshold{i}(n):\n    """Returns true when n is greater than {i}."""\n    return n <= {i}\n')

            def review(*extra):
                result = subprocess.run([BIN, "review", root, "--offline", "--device", "cpu",
                                         "--limit", "2", "--format", "json",
                                         "--progress", "off", *extra],
                                        capture_output=True, check=True, text=True, timeout=120)
                return json.loads(result.stdout)["analysis"]

            first, second, done = review(), review(), review()
            self.assertEqual([r["reviewed"] for r in (first, second, done)], [2, 4, 4])
            self.assertEqual([r["newly_reviewed"] for r in (first, second, done)], [2, 2, 0])
            self.assertEqual(second["assessments"][:2], first["assessments"])
            self.assertEqual(done["assessments"], second["assessments"])
            changed = root / first["assessments"][0]["path"]
            changed.write_text(changed.read_text() + "\nOTHER_VALUE = 10\n")
            offline = review("--memory-mib", "0")
            self.assertEqual(offline["reviewed"], 3)
            self.assertNotIn(changed.name, [r["path"] for r in offline["assessments"]])
            final = review()
            self.assertEqual(final["cache_hits"], 3)
            self.assertEqual(final["newly_reviewed"], 1)
            self.assertEqual(final["reviewed"], 4)


    def test_paging_replay_and_one_edit_across_restart(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # A fresh filename keeps earlier test runs from consuming this page.
            src = root / f"{root.name}.py"
            code = "".join(f'def threshold{i}(x):\n    """Returns true when x is greater than {i}."""\n'
                           f'    return x > {i}\n\n' for i in range(1, 4))
            src.write_text(code)
            first, second, done, replay = pages(root, [{}, {}, {}, {"resume": False}])
            self.assertEqual(first["status"], "complete", first.get("reason"))
            self.assertEqual([p["newly_reviewed"] for p in (first, second, done, replay)], [2, 1, 0, 0])
            self.assertEqual([p["remaining"] for p in (first, second, done)], [1, 0, 0])
            self.assertEqual(replay["cache_hits"], 2)
            self.assertEqual(replay["assessments"], first["assessments"])
            src.write_text(code.replace("x > 2", "x >= 2"))
            edited, = pages(root, [{}])
            self.assertEqual(edited["skipped_cached"], 0)
            self.assertEqual(edited["covered"], 2)
            self.assertEqual(edited["newly_reviewed"], 2)
            last, = pages(root, [{}])
            self.assertEqual(last["covered"], 3)
            self.assertCountEqual([r["symbol"] for r in edited["assessments"]+last["assessments"]],
                                  ["threshold1", "threshold2", "threshold3"])


if __name__ == "__main__":
    unittest.main()
