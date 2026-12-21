"""Black-box review of a generated change. Requires the built CLI."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

TOOL = Path(__file__).resolve().parents[2] / "target/debug/codeparity"


class ReviewChange(unittest.TestCase):
    def test_changed_contracts(self):
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp) / "base.json"
            root = Path(temp) / "repo"
            root.mkdir()
            env = dict(os.environ, CODEPARITY_HOME=str(Path(temp) / "storage"))

            def scan(*args, output="json"):
                return json.loads(subprocess.check_output([TOOL, "scan", root, "--format", output, *args], env=env))

            files = {
                "limits.py": "WAIT_MS = 5000  # 5 seconds\n",
                "policy.rs": "fn admit(n: i32) {\n    // When n >= 7\n    if n >= 7 { return; }\n}\n",
                "Book.java": "class Book {\n    /** @param id key */\n    int get(int id) { return 0; }\n}",
                "ui.ts": "/** Returns true. */\nexport function enabled() { return true; }",
                "old.js": "// Default 3\nconst LIMIT = 4;",
            }
            for path, source in files.items():
                (root / path).write_text(source)
            initial = scan()
            self.assertNotIn("comment_map", initial)
            self.assertEqual([f["subject"] for f in initial["findings"]], ["LIMIT"])
            base.write_text(json.dumps(initial))

            changes = {
                "limits.py": ("5000", "5500", "comment-value"),
                "policy.rs": ("if n >=", "if n >", "comment-condition"),
                "Book.java": ("int id", "int key", "comment-param"),
                "ui.ts": ("return true", "return false", "comment-return"),
            }
            for path, (before, after, _) in changes.items():
                (root / path).write_text(files[path].replace(before, after))
            (root / "old.js").write_text("\n" + files["old.js"])
            args = ("--baseline", base, "--new-only")
            result = scan(*args, "--comment-map")
            self.assertEqual(len(result["comment_map"]), 5)
            self.assertEqual(len(result["findings"]), len(changes))
            found = {f["evidence"][0]["path"]: f["rule"] for f in result["findings"]}
            self.assertEqual(found, {path: rule for path, (_, _, rule) in changes.items()})
            self.assertEqual([f["state"] for f in result["findings"]], ["new"] * 4)
            sarif = scan(*args, "--changed", "policy.rs", output="sarif")
            item, = sarif["runs"][0]["results"]
            self.assertEqual(item["ruleId"], "comment-condition")
            self.assertEqual(item["locations"][0]["physicalLocation"]["region"]["startLine"], 2)
            self.assertEqual(item["relatedLocations"][0]["physicalLocation"]["region"]["startLine"], 3)
            for path in changes:
                (root / path).write_text(files[path])
            self.assertFalse(scan(*args)["findings"])


if __name__ == "__main__":
    unittest.main()
