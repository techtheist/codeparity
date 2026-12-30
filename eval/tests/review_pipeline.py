"""Offline CLI and stdio integration against generated fixtures."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import unittest

BIN = Path(__file__).resolve().parents[2] / "target/debug/codeparity"


class ReviewPipeline(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "fixture"
        self.root.mkdir()
        self.home = self.root.parent / "storage"
        self.env = dict(os.environ, CODEPARITY_HOME=str(self.home), CI="true")
        self.source = self.root / "limit.py"
        self.source.write_text('def ok(count):\n    """Return true when count is at least 10."""\n    return count > 10\n')

    def cmd(self, *args, stdin="", check=True, default=False):
        if (args[0] in {"scan", "review"} and not default
                and not {"--format", "--full", "-o", "--output"}.intersection(args)):
            args = (*args, "--format", "json")
        if args[0] in {"review", "mcp"}:
            args = (*args, "--offline")
        return subprocess.run([BIN, *args], text=True, env=self.env, input=stdin,
                              capture_output=True, check=check, timeout=30)

    def git(self, *args):
        env = dict(self.env, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        return subprocess.run(["git", "-c", "user.name=Fixture", "-c", "user.email=test@example.invalid",
                               "-C", self.root, *args], env=env, text=True, check=True,
                              capture_output=True).stdout.strip()

    def commit(self):
        self.git("add", "--all")
        self.git("commit", "--allow-empty", "-m", "fixture")
        return self.git("rev-parse", "HEAD")

    def test_tracked_only_scopes_working_files_history_and_mcp(self):
        args = ("scan", self.root, "--tracked-only")
        self.assertEqual(self.cmd(*args, check=False).returncode, 1)
        self.git("init")
        (self.root / ".gitignore").write_text("local.py\nkeep.py\n")
        (self.root / "keep.py").write_text("def keep(): pass\n")
        self.git("add", "-f", "keep.py")
        self.commit()
        (self.root / "local.py").write_text('def private():\n    """Always returns true for private use."""\n    return False\n')
        (self.root / "extra.py").write_text("def extra(): pass\n")
        self.source.write_text("def current(): return True\n")
        full = json.loads(self.cmd("scan", self.root).stdout)
        self.assertEqual(full["coverage"]["files"][".py"], 4)
        baseline = self.root.parent / "base.json"
        baseline.write_text(json.dumps(full))
        self.assertEqual(self.cmd(*args, "--baseline", baseline, check=False).returncode, 1)
        report = json.loads(self.cmd(*args, "--comment-map").stdout)
        self.assertTrue(report["tracked_only"])
        self.assertEqual(report["progress"]["status"], "first")
        self.assertEqual(report["comment_map"], [])
        self.assertEqual({f["symbol"] for f in report["health"]["functions"]}, {"current", "keep"})
        review = json.loads(self.cmd("review", self.root, "--tracked-only", "--cpu").stdout)
        self.assertEqual(review["analysis"]["eligible"], 0)
        self.assertTrue(review["cache"]["index_hit"])
        calls = [dict(jsonrpc="2.0", id=0, method="initialize", params={}),
                 dict(jsonrpc="2.0", id=1, method="tools/call",
                      params=dict(name="review_repository", arguments={"tracked_only": False})),
                 dict(jsonrpc="2.0", id=2, method="tools/call", params=dict(name="review_repository"))]
        out = self.cmd("mcp", "--root", self.root, "--quick", "--tracked-only",
                       stdin="".join(json.dumps(c)+"\n" for c in calls))
        _, rejected, reply = [json.loads(line)["result"] for line in out.stdout.splitlines()]
        self.assertTrue(rejected["isError"])
        self.assertTrue(reply["structuredContent"]["tracked_only"])
        self.assertNotIn("local.py", out.stdout)
        self.git("add", "extra.py")
        self.assertEqual(json.loads(self.cmd(*args).stdout)["coverage"]["files"][".py"], 3)

    def test_tracked_only_auxiliary_files_and_dismissals(self):
        self.git("init")
        (self.root / "README.md").write_text("Open `demo/`.\n[Report](inventory.json) contains two widgets.\n")
        self.commit()
        (self.root / "inventory.json").write_text('{"widgets":[1]}')
        args = ("scan", self.root, "--tracked-only")
        report = json.loads(self.cmd(*args).stdout)
        self.assertFalse(any(f["rule"] == "linked-count" for f in report["findings"]))
        ref = next(f for f in report["findings"] if f["rule"] == "doc-path-missing")
        self.cmd("dismiss", ref["evidence"][0]["dismiss_id"], "--tracked-only", "--root", self.root,
                 "--reason", "tutorial")
        self.assertNotIn("dismissed", json.loads(self.cmd(*args).stdout))
        self.git("add", ".codeparity/dismissals.toml", "inventory.json")
        report = json.loads(self.cmd(*args).stdout)
        self.assertEqual(len(report["dismissed"]), 1)
        self.assertTrue(any(f["rule"] == "linked-count" for f in report["findings"]))

    def test_dismissal_keeps_surviving_guide_primary_after_deletion(self):
        self.git("init")
        target = self.root / "demo/read.md"
        target.parent.mkdir()
        target.write_text("Content.\n")
        (self.root / "README.md").write_text("## Tutorial\nOpen `demo/read.md`.\n## Setup\nOpen `demo/read.md`.\n")
        self.commit()
        target.unlink()
        report = json.loads(self.cmd("scan", self.root).stdout)
        ref = next(f for f in report["findings"] if f["rule"] == "doc-path-missing")
        self.cmd("dismiss", ref["evidence"][0]["dismiss_id"], "--root", self.root, "--reason", "tutorial")
        self.commit()
        args = ("scan", self.root, "--commit", "HEAD", "--max-findings", "0")
        run = self.cmd(*args, check=False)
        self.assertEqual(run.returncode, 3)
        report = json.loads(run.stdout)
        self.assertEqual(report["file_groups"][0]["path"], "README.md")
        loc = json.loads(self.cmd(*args, "--format", "sarif", check=False).stdout)["runs"][0]["results"][0]
        physical = loc["locations"][0]["physicalLocation"]
        self.assertEqual(physical["artifactLocation"]["uri"], "README.md")
        self.assertEqual(physical["region"]["startLine"], 4)
        self.assertIn("revision", loc["relatedLocations"][0]["properties"])

    def test_claim_population_uses_the_whole_tip(self):
        self.git("init")
        self.source.write_text('def left():\n    """Always returns true for local development."""\n    return False\n')
        base = self.commit()
        (self.root / "README.md").write_text("Documentation.\n")
        self.commit()
        def scan(*args):
            return json.loads(self.cmd("scan", self.root, *args).stdout)
        full = scan()
        self.assertGreater(full["analysis"]["eligible"], 0)
        for revision in [base, "HEAD"]:
            scoped = scan("--base", revision)
            self.assertEqual(scoped["health"]["metrics"]["contracts"], full["health"]["metrics"]["contracts"])
            self.assertEqual(scoped["analysis"]["eligible"], 0)

    def test_relocated_binary_works_with_an_empty_path(self):
        binary = self.root.parent / "codeparity"
        shutil.copyfile(BIN, binary)
        binary.chmod(0o700)
        env = dict(self.env, PATH="")
        (self.root / "audit.py").write_text("raise RuntimeError('must never import the target')\n")
        def run(*args):
            return subprocess.run([binary, *args, "--progress", "off"], env=env, cwd=self.root,
                                  text=True, check=True, capture_output=True, timeout=30).stdout
        args = ("scan", ".", "--format", "json")
        first = json.loads(run(*args))
        self.assertEqual(first["findings"][0]["rule"], "comment-return-boundary")
        self.assertTrue(json.loads(run(*args))["cache"]["index_hit"])
        self.assertEqual(json.loads(run(*args, "--refresh"))["findings"], first["findings"])
        self.assertIn("comment-return-boundary", run("scan", ".", "--format", "html"))
        cache = self.home / "cache"
        self.assertFalse((cache / "runtime").exists())
        self.assertFalse((cache / "parsers").exists())
        self.assertFalse(list(cache.rglob("*.py*")))

    def test_launch_retention_is_configurable_and_scoped(self):
        cache = self.home / "cache"
        key = "a" * 64
        def aged(path, days=61):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("fixture")
            stamp = time.time() - days * 86400
            os.utime(path, (stamp, stamp))
            return path
        old = [aged(cache / folder / (key + ".json")) for folder in ("history", "reports", "assessments")]
        old += [aged(cache / "reports" / (key * 2 + ".json")),
                aged(cache / "assessments" / (key + ".retry")),
                aged(cache / ("history-" + key + ".lock")),
                aged(cache / "runtime" / key[:16] / "audit.py"),
                aged(cache / "parsers/tree-sitter-language-pack/v2.2.0/bundles" / ("linux-x86_64-" + key + ".tar.zst"))]
        keep = [aged(cache / "reports" / "mine.json"), aged(cache / "runtime" / "other" / "audit.py"),
                aged(cache / "python-2.2.0" / "ready"), aged(cache / "parsers" / "lib.so"),
                aged(self.home / "models" / "weights"), aged(self.root / (key + ".json"))]
        link = cache / "history" / ("b"*64 + ".json")
        link.symlink_to(keep[-1])
        (cache / "merges").symlink_to(self.root, target_is_directory=True)
        young = aged(cache / "reports" / ("c"*64 + ".json"), 59)
        args = ("doctor", "--device", "cpu", "--progress", "off")
        self.env["CODEPARITY_CACHE_RETENTION_DAYS"] = "0"
        self.assertEqual(json.loads(self.cmd(*args).stdout)["cache_retention_days"], 0)
        self.assertTrue(all(p.exists() for p in old))
        self.assertNotEqual(self.cmd(*args, "--cache-retention-days", "bad", check=False).returncode, 0)
        self.assertTrue(all(p.exists() for p in old))
        del self.env["CODEPARITY_CACHE_RETENTION_DAYS"]
        self.assertEqual(json.loads(self.cmd(*args).stdout)["cache_retention_days"], 60)
        self.assertFalse(any(p.exists() for p in old))
        self.assertFalse(old[-2].parent.exists())
        self.assertTrue(young.exists())
        self.env["CODEPARITY_CACHE_RETENTION_DAYS"] = "0"
        self.cmd("scan", self.root, "--cache-retention-days", "30")
        self.assertFalse(young.exists())
        self.assertTrue(link.is_symlink())
        self.assertTrue(all(p.exists() for p in keep))

    def test_summary_and_complete_checklist(self):
        for n in range(60):
            (self.root / f"other_{n}.py").write_text(self.source.read_text())
        result = self.cmd("scan", self.root, default=True)
        self.assertFalse(result.stderr)
        repeated = self.cmd("scan", self.root, default=True).stdout
        self.assertIn("61 unchanged", repeated)
        self.assertIn("First complete scan", result.stdout)
        self.assertIn("## Evidence combinations", result.stdout)
        self.assertIn("## Changes since previous scan", repeated)
        self.assertIn("Findings · 61", result.stdout)
        self.assertRegex(result.stdout, r"(?:limit|other_\d+)\.py\n  Review · comment-return-boundary")
        self.assertNotIn("[ ]", result.stdout)
        self.assertEqual(result.stdout.count("  Next step  "), 10)
        self.assertIn("Top 10 of 61", result.stdout)
        self.assertNotIn("s1-f11 ", result.stdout)
        full = self.cmd("scan", self.root, "--full").stdout
        self.assertEqual(full.count("  Next step  "), 61)
        self.assertIn("## Coverage checklist", full)
        self.assertIn("Review · comment-return-boundary\n    [ ] s1-f1  L2 (comment)", full)
        for text in (result.stdout, repeated, full):
            for markup in ("## Contents", "###", "`", "**", "](#", "|", "Static matches only",
                           "Tests were not executed"):
                self.assertNotIn(markup, text)
            lines = text.splitlines()
            start = lines.index("## Evidence combinations") + 1
            header = lines[start]
            self.assertEqual(header.split(), ["Evidence", "Functions", "Share", "Change"])
            ends = [header.index(label) + len(label) for label in ("Functions", "Share", "Change")]
            for row in lines[start+1:start+6]:
                self.assertEqual(len(row), len(header))
                self.assertTrue(all(row[end-1] != " " for end in ends))
            self.assertRegex(lines[start+2], r"^Documentation only\s+61\s+100\.0%\s+(—|\+0)$")
        self.assertNotIn("+0.0 pp", repeated)
        rows = json.loads(self.cmd("scan", self.root, "--format", "json").stdout)["findings"]
        self.assertEqual(len(rows), 61)
        for item in rows:
            self.assertEqual(full.count(item["fingerprint"]), 1)
            for ref in item["evidence"]:
                self.assertIn(ref["path"], full)
                self.assertIn(f'L{ref["line"]} ({ref["role"]})', full)
        path = self.root.parent / "report.md"
        output = self.cmd("scan", self.root, "--output", path)
        self.assertIn("Full checklist saved", output.stdout)
        self.assertEqual(path.read_text(), full)
        retry = self.cmd("scan", self.root, "--full", "-o", path, check=False)
        self.assertNotEqual(retry.returncode, 0)
        self.assertEqual(path.read_text(), full)

    def health(self):
        return json.loads(self.cmd("scan", self.root, "--format", "json").stdout)

    def test_evidence_groups_and_previous_complete_scan(self):
        self.source.write_text("def threshold(n):\n    return n >= 5\n")
        first = self.health()
        self.assertEqual(first["progress"]["status"], "first")
        self.assertEqual(first["coverage"]["product_links"], dict(
            both=0, doc_only=0, test_only=0, neither=1, unresolved_name=0))
        guide = self.root / "README.md"
        guide.write_text("`threshold(5)` returns True.\n")
        doc = self.health()
        self.assertEqual(doc["coverage"]["product_links"]["doc_only"], 1)
        self.assertEqual(doc["progress"]["before"]["product_links"]["neither"], 1)
        test = self.root / "test_limit.py"
        test.write_text("from limit import threshold as ok\ndef test_threshold():\n    assert ok(5)\n")
        both = self.health()
        self.assertEqual(both["coverage"]["product_links"]["both"], 1)
        self.assertEqual(both["progress"]["changed_combinations"], 1)
        self.assertEqual(both["progress"]["transitions"], [
            dict(path="limit.py", line=1, symbol="threshold", **{"from":"doc_only", "to":"both"})])
        self.assertEqual(both["progress"]["before"]["metrics"]["combined"]["matched"], 0)
        metrics = both["health"]["metrics"]
        for key in ("matched_tests","documentation","assertions","combined","boundaries","docs_and_assertions","examples"):
            self.assertEqual(metrics[key], dict(matched=1, total=1), key)
        self.assertTrue(self.health()["cache"]["index_hit"])
        guide.unlink()
        only_test = self.health()
        self.assertEqual(only_test["coverage"]["product_links"]["test_only"], 1)
        self.source.write_text("def !")
        bad = self.cmd("scan", self.root, check=False, default=True)
        self.assertNotEqual(bad.returncode, 0)
        self.source.write_text("def threshold(n):\n    return n > 5\n")
        updated = self.health()
        self.assertEqual(updated["progress"]["previous"], only_test["cache"]["snapshot"])
        self.assertEqual(updated["progress"]["new"], [updated["findings"][0]["fingerprint"]])
        self.assertIn("no matched test update", str(updated["progress"]["changes"]))
        test.unlink()
        # A failed export must leave the last successful baseline in place.
        self.assertNotEqual(self.cmd("scan", self.root, "-o", self.source, check=False).returncode, 0)
        removed = self.health()
        self.assertIn("Previously matched test", str(removed["progress"]["changes"]))
        self.assertEqual(removed["progress"]["resolved"], updated["progress"]["new"])
        self.assertEqual(removed["coverage"]["product_links"]["neither"], 1)
        self.assertEqual(self.health()["progress"]["changed_combinations"], 0)

    def test_repair_preserves_comparison_without_claiming_agreement(self):
        before = self.health()
        self.source.write_text(self.source.read_text().replace("> 10", ">= 10"))
        result = self.health()
        self.assertEqual(result["progress"]["resolved"], [before["findings"][0]["fingerprint"]])
        self.assertEqual(result["health"]["metrics"]["contracts"], dict(matched=1, total=1))
        self.assertEqual(result["health"]["agreements"], 0)
        self.source.write_text(self.source.read_text().replace("Return true", "Returns true"))
        changed = self.health()["progress"]["changes"]
        self.assertEqual(changed[0]["reasons"], ["Documentation changed while code stayed the same"])

    def test_opposite_transitions_and_cached_markdown_targets(self):
        self.source.write_text("def left(): return True\ndef right(): return False\n")
        guide = self.root / "README.md"
        guide.write_text("`left` [settings](config.ini)\n")
        self.assertEqual(self.health()["health"]["hygiene"][0]["rule"], "missing-link")
        (self.root / "config.ini").write_text("")
        self.assertEqual(self.health()["health"]["hygiene"], [])
        guide.write_text("`right` [settings](config.ini)\n")
        full = self.cmd("scan", self.root, "--full").stdout
        self.assertIn("Documentation only → Neither found · 1", full)
        self.assertIn("Neither found → Documentation only · 1", full)
        self.assertIn("Changes in evidence group · 2", full)
        self.assertIn("left · limit.py:1 — Documentation only → Neither found", full)

    def test_resolution_scope_and_separate_assertions(self):
        self.source.write_text("def value(n): return n\ndef load(n): return n\n")
        (self.root / "other.py").write_text("def value(n): return n+1\n")
        (self.root / "test_limit.py").write_text(
            "from limit import value, load\n"
            "def test_call():\n    load(1)\n    assert value(2)==2\n"
            "@pytest.mark.skip\ndef test_ignored():\n    assert load(4)==4\n")
        (self.root / "examples").mkdir()
        (self.root / "examples/demo.py").write_text("def demo(): pass")
        result = self.health()["health"]
        self.assertEqual(result["support"], 1)
        self.assertEqual(result["tests"], 2)
        self.assertEqual(result["ignored_tests"], 1)
        self.assertEqual(result["product_links"], dict(
            both=0, doc_only=0, test_only=2, neither=0, unresolved_name=1))
        self.assertEqual(result["metrics"]["assertions"], dict(matched=1,total=3))
        self.assertEqual(result["metrics"]["matched_tests"], dict(matched=2,total=3))

    def test_helpers_shadowed_imports_and_iterator_methods_are_not_free_function_calls(self):
        self.source.write_text("def ok(): return True\ndef load(): return True\ndef read(): return True\n")
        (self.root / "test_limit.py").write_text(
            "from limit import load, read\n"
            "def ok(): return True\n"
            "def test_it(load):\n    assert ok()\n    assert load()\n    assert read()\n")
        (self.root / "lib.rs").write_text(
            "fn count()->usize { 0 }\n"
            "#[test] fn check(){ assert_eq!(vec![1].iter().count(), 1); }\n")
        linked = {row["name"]: row["links"] for row in self.health()["health"]["functions"]}
        self.assertEqual(linked, {"ok":"neither", "load":"neither", "read":"test_only", "count":"neither"})

    def test_indirect_helper_evidence_and_cache(self):
        self.source.write_text("def ok(n): return n >= 10\n")
        folder = self.root / "tests"
        folder.mkdir()
        helper = folder / "helpers.py"
        helper.write_text("from limit import ok\ndef verify(): assert ok(10)\n")
        (folder / "test_it.py").write_text("from .helpers import verify as check\ndef test_it(): check()\n")
        h = self.health()["health"]
        self.assertEqual(h["metrics"]["indirect_assertions"], dict(matched=1, total=1))
        self.assertEqual(h["metrics"]["assertions"], dict(matched=0, total=1))
        self.assertEqual(h["metrics"]["matched_tests"], dict(matched=0, total=1))
        self.assertFalse(h["hygiene"])
        full = self.cmd("scan", self.root, "--full").stdout
        self.assertIn("Indirect assertion · ok", full)
        self.assertIn("via tests/test_it.py:2", full)
        self.assertIn("check tests/helpers.py:2", full)
        self.assertTrue(self.health()["cache"]["index_hit"])
        helper.write_text("from limit import ok\ndef verify(): ok(10)\n")
        changed = self.health()
        self.assertFalse(changed["cache"]["index_hit"])
        self.assertEqual(changed["health"]["maintenance_counts"], {"no-assertion":1})
        self.assertEqual(changed["health"]["metrics"]["indirect_assertions"]["matched"], 0)
        self.assertTrue(changed["health"]["functions"][0]["indirect_tests"])

    def test_competing_test_expectations_and_message_arguments(self):
        self.source.write_text("def read(n): return external(n)\n")
        (self.root / "test_limit.py").write_text(
            "from limit import read\n"
            "def test_first(): assert read(7) == 1\n"
            "def test_second(): assert read(7) == 2\n")
        (self.root / "lib.rs").write_text(
            'fn measure()->u8 { 1 }\nfn message()->u8 { 2 }\n'
            '#[test] fn check(){ assert_eq!(measure(), 1, "{}", message()); }\n')
        result = self.health()
        self.assertFalse(result["findings"])
        self.assertEqual(result["health"]["maintenance_counts"], {"test-expectations": 1})
        linked = {row["name"]:row["links"] for row in result["health"]["functions"]}
        self.assertEqual(linked, {"read":"test_only", "measure":"test_only", "message":"neither"})

    def test_revision_and_other_checkout_leave_baseline_alone(self):
        self.git("init","-q")
        initial = self.health()
        commit = self.commit()
        self.source.write_text("def f(): return 0")
        rev = json.loads(self.cmd("scan", self.root, "--commit", commit).stdout)
        self.assertEqual(rev["progress"]["status"], "revision")
        sibling = self.root.parent / "elsewhere"
        sibling.mkdir()
        other = json.loads(self.cmd("scan", sibling, "--format","json").stdout)
        self.assertEqual(other["progress"]["status"], "first")
        self.assertEqual(other["health"]["metrics"]["documentation"], dict(matched=0,total=0))
        result = self.health()
        self.assertEqual(result["progress"]["previous"], initial["cache"]["snapshot"])
        self.assertEqual(len(result["progress"]["resolved"]),1)

    def test_supported_languages(self):
        self.source.unlink()
        files = {
            "lib.rs":"/// Evaluate.\npub fn ready()->bool { true }\n#[test] fn check(){assert!(ready());}",
            "Use.java":"class Use { /** Answers. */\npublic int answer(){return 3;} }",
            "my.ts":"export const plus = (n:number) => n+1;",
            "my.test.ts":"it('plus',()=>{expect(plus(0)).toBe(1)})",
            "file.js":"export function main(){return 1}",
            "foo.go":"package foo\n// Foo returns two.\nfunc Foo() int {return 2}\n",
            "foo_test.go":'package foo\nfunc TestFoo(t *testing.T){if Foo()!=2 { t.Error("bad") }}\n',
        }
        for name,source in files.items():
            (self.root / name).write_text(source)
        h=self.health()["health"]
        self.assertEqual(h["product_candidates"],5)
        self.assertEqual(h["tests"],3)
        self.assertEqual(h["metrics"]["assertions"]["matched"],3)
        self.assertEqual(h["product_links"]["both"],2)
        self.assertEqual(sum(h["product_links"].values()),5)

    def test_empty_and_incomplete_markdown(self):
        self.source.write_text("def ok(): return True")
        self.assertIn("Findings · 0", self.cmd("scan", self.root, default=True).stdout)
        self.source.write_text("def (bad: pass")
        result = self.cmd("scan", self.root, check=False, default=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("INCOMPLETE", result.stdout)
        self.assertIn("limit.py", result.stdout)

    def test_native_contracts_and_openapi_cache(self):
        self.source.write_text('from fastapi import FastAPI\napp=FastAPI()\n'
                               '@app.get("/x")\ndef api(q: int = 1): return q\n'
                               'def rank(items):\n    """Returns items in descending order."""\n    return sorted(items)')
        spec = self.root / "openapi.json"
        spec.write_text('{"openapi":"3.1.0","paths":{"/x":{"get":{"parameters":'
                        '[{"name":"q","in":"query","required":true}]}}}}')
        args = ("scan", self.root, "--format", "json")
        first = json.loads(self.cmd(*args).stdout)
        self.assertEqual({x["rule"] for x in first["findings"]}, {"python-order", "openapi-query-required"})
        self.assertTrue(json.loads(self.cmd(*args).stdout)["cache"]["index_hit"])
        spec.write_text(spec.read_text().replace("true", "false"))
        fixed = json.loads(self.cmd(*args).stdout)
        self.assertFalse(fixed["cache"]["index_hit"])
        self.assertEqual([x["rule"] for x in fixed["findings"]], ["python-order"])

    def test_historical_symbols_rename_delete_and_repair(self):
        self.git("init", "-q")
        self.source.write_text("def parse_count(value):\n    return int(value)\n")
        doc = self.root / "README.md"
        doc.write_text("Call `parse_count()` here. Ignore `invented_name()`.\n")
        base = self.commit()
        self.source.write_text("def read_count(value):\n    return int(value)\n")
        changed = self.commit()
        args = ["scan", self.root, "--base", base, "--head", changed]
        report = json.loads(self.cmd(*args).stdout)
        item, = report["findings"]
        self.assertEqual(item["rule"], "doc-symbol-removed")
        self.assertEqual(item["evidence"][1]["revision"], base)
        self.assertEqual(item["suggestions"][0]["after"], "`read_count()`")
        sarif = json.loads(self.cmd(*args, "--format", "sarif").stdout)
        result, = sarif["runs"][0]["results"]
        self.assertEqual(result["relatedLocations"][0]["properties"]["revision"], base)
        self.assertIn("fixes", result)
        self.assertTrue(json.loads(self.cmd(*args).stdout)["cache"]["index_hit"])
        doc.write_text("Call `read_count()` here.\n")
        repair = self.commit()
        self.assertFalse(json.loads(self.cmd(*args[:-1], repair).stdout)["findings"])
        self.source.unlink()
        deleted = self.commit()
        item, = json.loads(self.cmd("scan", self.root, "--commit", deleted).stdout)["findings"]
        self.assertEqual(item["subject"], "read_count")
        self.assertNotIn("suggestions", item)
        self.assertEqual(item["evidence"][1]["revision"], repair)

    def test_ambiguous_symbol_replacements_and_new_mentions(self):
        self.git("init", "-q")
        self.source.write_text("def read_count(): pass\ndef read_number(): pass\n")
        doc = self.root / "README.md"
        doc.write_text("Call `read_count()`.\n")
        self.commit()
        self.source.write_text("def parse_count(): pass\ndef parse_number(): pass\n")
        doc.write_text("Call `read_count()` or `read_number()`.\n")
        head = self.commit()
        report = json.loads(self.cmd("scan", self.root, "--commit", head).stdout)
        item, = report["findings"]
        self.assertEqual(item["subject"], "read_count")
        self.assertNotIn("suggestions", item)

    def test_history_excludes_annotated_tests_in_product_files(self):
        self.git("init", "-q")
        rust = self.root / "lib.rs"
        java = self.root / "App.java"
        rust.write_text("#[test] fn plain_case() {}\n#[tokio::test] async fn async_case() {}\n"
                        "#[cfg(test)] mod checks { fn helper_case() {} }\n"
                        "#[cfg(not(test))] pub fn public_api() {}\n")
        java.write_text('class App { @org.junit.Test public void runCase() {} @Note("@Test") void runApp() {} }')
        (self.root / "README.md").write_text(
            "`plain_case()` `async_case()` `helper_case()` `public_api()` `runCase()` `runApp()`\n")
        self.commit()
        rust.write_text("")
        java.write_text("class App {}")
        report = json.loads(self.cmd("scan", self.root, "--commit", self.commit()).stdout)
        self.assertCountEqual([r["subject"] for r in report["findings"] if r["rule"] == "doc-symbol-removed"],
                              ["public_api", "runApp"])

    def test_history_multiple_languages_and_surviving_symbol(self):
        self.git("init", "-q")
        self.source.unlink()
        files = {
            "src/lib.rs": "pub fn rust_sum(n: i64) -> i64 { n + 1 }",
            "api.go": "package api\ntype Calc struct{}\nfunc (c *Calc) GoSum(n int) int { return n + 1 }",
            "Sum.java": "class Sum { int javaSum(int n){return n+1;} }",
            "app.ts": "export const tsSum = (n: number) => n+1;",
            "app.js": "export function jsSum(n){return n+1;}",
            "lib.py": "class OldClient:\n    pass\n",
        }
        for name, source in files.items():
            (self.root / name).parent.mkdir(exist_ok=True)
            (self.root / name).write_text(source)
        (self.root / "README.md").write_text(
            "`rust_sum()` `Calc.GoSum()` `Sum.javaSum()` `tsSum()` `jsSum()` `OldClient`\n")
        self.commit()
        for name, source in files.items():
            (self.root / name).write_text(source.replace("sum", "add").replace("Sum(", "Add(")
                                         .replace("tsSum", "tsAdd").replace("Old", "New"))
        (self.root / "elsewhere.js").write_text(files["app.js"])
        head = self.commit()
        report = json.loads(self.cmd("scan", self.root, "--commit", head).stdout)
        self.assertCountEqual([r["subject"] for r in report["findings"] if r["rule"] == "doc-symbol-removed"],
                              ["rust_sum", "Calc.GoSum", "Sum.javaSum", "tsSum", "OldClient"])

    def test_scan_and_assisted_review_share_git_scope_without_sharing_inference(self):
        self.git("init", "-q")
        self.source.write_text("def ok(count): return count > 10\n")
        base = self.commit()
        self.source.write_text('def ok(count):\n    """Return true when count is at least 10."""\n    return count > 10\n')
        head = self.commit()
        self.source.write_text("uncommitted syntax error!")
        for scope in (["--base", base], ["--commit", head]):
            scan = json.loads(self.cmd("scan", self.root, *scope).stdout)
            self.assertTrue(scan["complete"])
            self.assertEqual(scan["scope"]["head"], head)
            self.assertEqual(scan["analysis"]["status"], "skipped")
            self.assertEqual(scan["analysis"]["reviewed"], 0)
            self.assertNotIn("final_review", scan)
            self.assertFalse((self.home / "models").exists())
            review = json.loads(self.cmd("review", self.root, *scope, "--memory-mib", "0").stdout)
            self.assertEqual(review["scope"], scan["scope"])
            self.assertEqual(review["findings"], scan["findings"])
            self.assertTrue(review["cache"]["index_hit"])
            self.assertEqual(review["analysis"]["status"], "unavailable")
            refreshed = json.loads(self.cmd("scan", self.root, *scope, "--refresh").stdout)
            self.assertFalse(refreshed["cache"]["index_hit"])
            self.assertEqual(refreshed["analysis"]["reason"], "disabled")

    def test_scan_filters_and_baselines_leave_full_cache_and_history_intact(self):
        self.git("init", "-q")
        self.commit()
        original = self.health()
        baseline = self.root.parent / "baseline.json"
        baseline.write_text(json.dumps(original))
        (self.root / "added.py").write_text(self.source.read_text())
        head = self.commit()
        args = ["scan", self.root, "--baseline", baseline, "--new-only"]
        changed = json.loads(self.cmd(*args, "--changed", "added.py", "--changed", "limit.py").stdout)
        self.assertEqual(changed["progress"]["status"], "filtered")
        self.assertTrue(changed["filtered"])
        finding, = changed["findings"]
        self.assertEqual(finding["state"], "new")
        self.assertEqual(finding["evidence"][0]["path"], "added.py")
        self.assertEqual(changed["coverage"]["context_findings"], 2)
        self.assertFalse(json.loads(self.cmd(*args, "--changed", "limit.py").stdout)["findings"])
        revision = json.loads(self.cmd(*args, "--commit", head).stdout)
        self.assertEqual(revision["findings"], changed["findings"])
        self.assertEqual(revision["progress"]["status"], "revision")
        full = self.health()
        self.assertTrue(full["cache"]["index_hit"])
        self.assertEqual(full["progress"]["previous"], original["cache"]["snapshot"])
        self.assertEqual(len(full["findings"]), 2)
        self.assertTrue(all("state" not in f for f in full["findings"]))
        sarif = json.loads(self.cmd(*args[:-1], "--format", "sarif").stdout)
        self.assertCountEqual([f["baselineState"] for f in sarif["runs"][0]["results"]], ["new", "unchanged"])
        baseline.write_text(json.dumps(changed))
        self.assertNotEqual(self.cmd(*args, check=False).returncode, 0)
        self.assertNotEqual(self.cmd("scan", self.root, "--changed", "../bad.py", check=False).returncode, 0)
        self.assertNotEqual(self.cmd("scan", self.root, "--new-only", check=False).returncode, 0)

    def test_scan_detailed_json_and_existing_audit_baseline(self):
        (self.root / "inventory.json").write_text('{"widgets": [1, 2]}')
        (self.root / "README.md").write_text("[Report](inventory.json) contains two widgets.")
        expected = json.loads(self.cmd("scan", self.root, "--comment-map", "--links").stdout)
        baseline = self.root.parent / "audit.json"
        # Older complete reports remain usable as finding baselines.
        legacy = {k: expected[k] for k in ("complete", "filtered", "findings", "coverage")}
        baseline.write_text(json.dumps(dict(legacy, schema="audit/1")))
        self.health()
        detailed = json.loads(self.cmd("scan", self.root, "--comment-map", "--links", "--baseline", baseline).stdout)
        for key in ("comment_map", "links"):
            self.assertTrue(detailed[key])
            self.assertEqual(detailed[key], expected[key])
        self.assertEqual(detailed["findings"][0]["state"], "existing")
        plain = self.health()
        self.assertTrue(plain["cache"]["index_hit"])
        self.assertNotIn("comment_map", plain)
        self.assertNotIn("links", plain)
        for flag in ("--links", "--comment-map"):
            self.assertNotEqual(self.cmd("scan", self.root, flag, "--format", "text", check=False).returncode, 0)

    def test_static_and_assisted_options_are_distinct(self):
        for command in ("scan", "review"):
            help_text = self.cmd(command, "--help").stdout
            for flag in ("--base", "--head", "--commit", "--refresh"):
                self.assertIn(flag, help_text)
            self.assertNotIn("--quick", help_text)
            for flag in ("--device", "--offline", "--limit"):
                self.assertEqual(flag in help_text, command == "review")
        self.assertIn("--offline", self.cmd("mcp", "--help").stdout)
        self.assertNotIn("--offline", self.cmd("doctor", "--help").stdout)
        for flags in (["review", "--quick"], ["review", "--limit", "0"],
                      ["scan", "--device", "cpu"], ["scan", "--merge-limit", "1"],
                      ["scan", "--behavior", "--commit", "HEAD"], ["scan", "--limit", "1", "--base", "main"],
                      ["scan", "--code-first", "--refresh"]):
            result = self.cmd(flags[0], self.root, *flags[1:], check=False)
            self.assertNotEqual(result.returncode, 0, flags)
            self.assertNotIn("panicked", result.stderr)
            self.assertNotIn("not a git repository", result.stderr)

    def test_git_blob_separator_is_independent_of_file_newlines(self):
        self.git("init", "-q")
        (self.root / "a.py").write_bytes(b"")
        self.source.write_text(self.source.read_text().rstrip("\n"))
        (self.root / "z.py").write_text(self.source.read_text().replace("ok", "another") + "\n")
        revision = self.commit()
        report = json.loads(self.cmd("scan", self.root, "--commit", revision).stdout)
        self.assertTrue(report["complete"])
        self.assertCountEqual([f["evidence"][0]["path"] for f in report["findings"]],
                              [self.source.name, "z.py"])

    def test_revision_scope_and_multiple_commits(self):
        self.git("init", "-q")
        file = self.root / "name with space.py"
        file.write_text(self.source.read_text().replace("ok", "another"))
        start = self.commit()
        renamed = self.root / "π\tfile.py"
        file.rename(renamed)
        rename = self.commit()
        renamed.write_text(renamed.read_text().replace("count > 10", "count >= 10"))
        repair = self.commit()
        renamed.unlink()
        deleted = self.commit()
        empty = self.commit()
        self.source.write_text("invalid syntax !")
        args = ["scan", self.root]
        reports = json.loads(self.cmd(*args, "--commit", start, "--commit", f"{rename},{repair},{deleted},{empty}").stdout)
        self.assertEqual([r["scope"]["head"] for r in reports], [start, rename, repair, deleted, empty])
        self.assertIsNone(reports[0]["scope"]["base"])
        self.assertEqual([len(r["findings"]) for r in reports], [2, 1, 0, 0, 0])
        self.assertEqual(reports[1]["scope"]["paths"], [renamed.name])
        self.assertEqual(reports[1]["analysis"]["ranking"][0]["path"], renamed.name)
        self.assertNotIn("edited_code", reports[1]["analysis"]["ranking"][0]["factors"])
        self.assertGreater(reports[2]["analysis"]["ranking"][0]["factors"]["edited_code"], 0)
        self.assertEqual(reports[-1]["analysis"]["eligible"], 0)
        self.assertEqual(reports[-1]["scope"]["changed_files"], 0)
        self.assertEqual(self.source.read_text(), "invalid syntax !")
        self.assertTrue(json.loads(self.cmd(*args, "--commit", repair).stdout)["cache"]["index_hit"])
        self.assertNotEqual(self.cmd(*args, "--commit", "bad-ref", check=False).returncode, 0)
        self.assertNotEqual(self.cmd(*args, "--head", repair, check=False).returncode, 0)
        self.assertNotEqual(self.cmd(*args, "--commit", start, "--base", start, check=False).returncode, 0)
        for fmt in ("markdown", "text", "sarif", "html"):
            out = self.cmd(*args, "--commit", f"{rename},{repair}", "--format", fmt).stdout
            self.assertIn(rename, out)
            self.assertIn(repair, out)
            if fmt == "sarif":
                self.assertEqual(len(json.loads(out)["runs"]), 2)

    def test_pr_merge_base_and_unchanged_contract(self):
        self.git("init", "-q")
        flag = self.root / "app.go"
        flag.write_text('package main\nimport "flag"\nvar n = flag.Int("jobs", 2, "workers")\n')
        (self.root / "README.md").write_text("| Option | Default |\n| -jobs | 2 |\n")
        ancestor = self.commit()
        flag.write_text(flag.read_text().replace("2,", "3,"))
        tip = self.commit()
        self.git("switch", "-c", "other", ancestor)
        (self.root / "different.py").write_text(self.source.read_text())
        target = self.commit()
        report = json.loads(self.cmd("scan", self.root, "--base", target, "--head", tip).stdout)
        self.assertEqual(report["scope"]["base"], ancestor)
        self.assertEqual(report["scope"]["paths"], ["app.go"])
        self.assertEqual([f["rule"] for f in report["findings"]], ["go-flag-default"])
        self.assertEqual({e["path"] for e in report["findings"][0]["evidence"]}, {"app.go", "README.md"})
        self.assertEqual(self.git("rev-parse", "HEAD"), target)
        calls = [dict(jsonrpc="2.0", id=0, method="initialize", params={})]
        for i, args in enumerate([{}, {"budget_seconds":0}, {"budget_seconds":3}, {"head":target}], 1):
            calls.append(dict(jsonrpc="2.0", id=i, method="tools/call",
                              params=dict(name="review_repository", arguments=args)))
        output = self.cmd("mcp", "--root", self.root, "--quick", "--budget-seconds", "2",
                          "--base", target, "--head", tip, stdin="".join(json.dumps(c)+"\n" for c in calls))
        replies = [json.loads(r)["result"] for r in output.stdout.splitlines()]
        self.assertEqual(replies[1]["structuredContent"]["scope"], report["scope"])
        self.assertTrue(all(r["isError"] for r in replies[2:]))

    def test_unlimited_and_large_cached_rankings(self):
        self.source.write_text("\n".join(f'def test{i}(n):\n    """Returns true when n is above {i}."""\n    return n > {i}\n' for i in range(119)))
        args = ["review", self.root, "--memory-mib", "0"]
        first = json.loads(self.cmd(*args).stdout)
        self.assertEqual(first["analysis"]["limit"], 24)
        self.assertEqual(first["analysis"]["budget_seconds"], 240)
        self.assertEqual(len(first["analysis"]["ranking"]), 24)
        all_rows = json.loads(self.cmd(*args, "--all").stdout)
        self.assertTrue(all_rows["cache"]["index_hit"])
        self.assertIsNone(all_rows["analysis"]["limit"])
        self.assertEqual(all_rows["analysis"]["budget_seconds"], 0)
        self.assertEqual(len(all_rows["analysis"]["ranking"]), 119)
        large = json.loads(self.cmd(*args, "--limit", "111", "--budget-seconds", "15").stdout)
        self.assertEqual(large["analysis"]["ranking"], all_rows["analysis"]["ranking"][:111])
        self.assertNotEqual(self.cmd(*args, "--all", "--limit", "1", check=False).returncode, 0)


    def test_scan_text_is_explicit_in_pipes_and_preserves_locations(self):
        args = ["scan", self.root]
        out = self.cmd(*args, "--format", "text")
        self.assertFalse(out.stderr)
        self.assertIn("0 direct · 1 to review · rules only", out.stdout)
        self.assertIn("limit.py\n  Review · comment-return-boundary\n    f1  L2 (comment) ↔ L3 (implementation)", out.stdout)
        self.assertIn("count = 10", out.stdout)
        self.assertEqual(json.loads(self.cmd(*args).stdout)["schema"], "review/1")
        self.source.write_text("def ok():\n    return True\n")
        self.assertIn("0 direct · 0 to review", self.cmd(*args, "--format", "stdout").stdout)

    @unittest.skipUnless(hasattr(os, "openpty"), "requires a pseudo-terminal")
    def test_auto_progress_requires_both_terminals_and_no_ci(self):
        for stdout_tty, stderr_tty, ci in (
            (True, True, None), (True, True, ""), (True, True, "true"),
            (False, True, None), (True, False, None), (False, False, None),
        ):
            with self.subTest(stdout_tty=stdout_tty, stderr_tty=stderr_tty, ci=ci):
                env = self.env.copy()
                if ci is None:
                    env.pop("CI")
                else:
                    env["CI"] = ci
                master, terminal = os.openpty()
                try:
                    proc = subprocess.run(
                        [BIN, "review", self.root, "--format", "text",
                         "--cpu", "--offline", "--memory-mib", "0"],
                        stdout=terminal if stdout_tty else subprocess.PIPE,
                        stderr=terminal if stderr_tty else subprocess.PIPE,
                        env=env, check=True, timeout=15)
                    os.set_blocking(master, False)
                    with os.fdopen(master, "rb", closefd=False) as output:
                        text = (output.read() or b"") + (proc.stdout or b"") + (proc.stderr or b"")
                    self.assertIn(b"pairs", text)
                    self.assertEqual(b"Checking analysis environment" in text,
                                     stdout_tty and stderr_tty and ci is None)
                finally:
                    os.close(terminal)
                    os.close(master)

    def test_shared_index_progress_and_refresh(self):
        args = ["scan", self.root]
        first = self.cmd(*args, "--progress", "json")
        report = json.loads(first.stdout)
        self.assertFalse(report["cache"]["index_hit"])
        self.assertEqual(report["analysis"]["eligible"], 1)
        self.assertNotIn("final_review", report)
        events = [json.loads(line) for line in first.stderr.splitlines()]
        self.assertIn(str(self.home), events[0]["message"])
        ticks = [e["progress"] for e in events[1:]]
        self.assertEqual(sorted(set(ticks)), ticks)
        self.assertEqual(ticks[-1], 100)
        reqs = [dict(method="initialize", id=0, params={"protocolVersion":"2025-06-18"}),
                dict(method="notifications/initialized"), dict(method="tools/list", id=1)]
        for i, params in enumerate([{"quick":False}, {"root":"/"}, {"limit":2}, {"locale":"de"}, {"merge_limit":0}], 2):
            reqs.append(dict(method="tools/call", id=i, params=dict(name="review_repository",
                        arguments=params, _meta=dict(progressToken="agent"))))
        stdin = "".join(json.dumps(dict(jsonrpc="2.0", **r))+"\n" for r in reqs)
        out = self.cmd("mcp", "--root", self.root, "--limit", "1", "--quick", "--progress", "off", stdin=stdin)
        self.assertFalse(out.stderr)
        messages = list(map(json.loads, out.stdout.splitlines()))
        responses = {msg["id"]:msg["result"] for msg in messages if "id" in msg}
        self.assertEqual(responses[0]["protocolVersion"], "2025-06-18")
        self.assertEqual(responses[0]["serverInfo"]["name"], "codeparity")
        self.assertEqual(len(responses[1]["tools"]), 2)
        second = responses[2]["structuredContent"]
        self.assertTrue(second["cache"]["index_hit"])
        self.assertEqual(second["analysis"]["reason"], "disabled")
        self.assertTrue(all(responses[i]["isError"] for i in (3, 4, 5, 6)))
        progress = [msg["params"] for msg in messages if msg.get("method")=="notifications/progress"]
        self.assertTrue(all(p["progressToken"]=="agent" for p in progress))
        self.assertEqual(progress[-1]["progress"], 100)
        self.assertFalse(json.loads(self.cmd(*args, "--refresh").stdout)["cache"]["index_hit"])
        self.source.write_text(self.source.read_text().replace("> 10", ">= 10"))
        self.assertFalse(json.loads(self.cmd(*args).stdout)["cache"]["index_hit"])
        self.assertFalse((self.home / "models").exists())

    def test_revision_review_tracks_explicit_doc_region(self):
        self.git("init", "-q")
        guide = self.root / "guide.md"
        guide.write_text("# Billing\n")
        self.source.write_text("# @doc guide.md #billing\nrate = 3\n# @doc -\nother = 2\n")
        base = self.commit()
        self.source.write_text(self.source.read_text().replace("other = 2", "other = 1"))
        outside = self.commit()
        self.source.write_text(self.source.read_text().replace("rate = 3", "rate = 4"))
        inside = self.commit()
        guide.write_text("# Billing\nReview the effective rate.\n")
        updated = self.commit()
        cmd = ["scan", self.root, "--base", base, "--head"]
        for head in (outside, updated):
            self.assertFalse(json.loads(self.cmd(*cmd, head).stdout)["findings"])
        item, = json.loads(self.cmd(*cmd, inside).stdout)["findings"]
        self.assertEqual((item["rule"], item["kind"]), ("doc-owner-change", "review"))
        self.assertEqual({(ref["path"], ref["line"]) for ref in item["evidence"]},
                         {("limit.py", 1), ("limit.py", 2), ("guide.md", 1)})
        output = json.loads(self.cmd("scan", self.root, "--commit", inside).stdout)
        self.assertEqual(output["findings"], [item])

    def test_static_guide_checks_follow_metadata_and_git(self):
        self.source.write_text('import os\nregion = os.environ["CLOUD_REGION"]\n')
        (self.root / "README.md").write_text("Use `npm run verify`.\n")
        pkg = self.root / "package.json"
        pkg.write_text('{"scripts":{"verify":"do-not-run"},"engines":{"node":">=20"}}')
        template = self.root / ".env.example"
        template.write_text("CLOUD_REGION=never-print-this\n")
        workflow = self.root / ".github/workflows/test.yml"
        workflow.parent.mkdir(parents=True)
        workflow.write_text("- uses: actions/setup-node@v4\n  with:\n    node-version: 20\n")
        self.git("init", "-q")
        base = self.commit()
        cmd = ["scan", self.root]
        self.assertFalse(json.loads(self.cmd(*cmd).stdout)["findings"])
        self.assertTrue(json.loads(self.cmd(*cmd).stdout)["cache"]["index_hit"])
        expected = set()
        for path, old, new, rule in [(pkg, "verify", "check", "package-script"),
                                     (template, "REGION", "REGON", "env-template-key"),
                                     (workflow, "20", "18", "runtime-requirement")]:
            path.write_text(path.read_text().replace(old, new))
            output = self.cmd(*cmd).stdout
            self.assertNotIn("never-print-this", output)
            report = json.loads(output)
            self.assertFalse(report["cache"]["index_hit"])
            expected.add(rule)
            self.assertEqual({item["rule"] for item in report["findings"]}, expected)
        head = self.commit()
        report = json.loads(self.cmd(*cmd, "--base", base, "--head", head).stdout)
        self.assertEqual(report["scope"]["indexed_changes"], 3)
        self.assertEqual({item["rule"] for item in report["findings"]}, expected)
        self.assertEqual(report["analysis"]["reviewed"], 0)

    def test_auxiliary_input_and_formats(self):
        (self.root/"README.md").write_text("Two widgets in [the report](report.json).\n")
        aux = self.root/"report.json"
        aux.write_text('{"widgets":[1,2]}')
        first = self.cmd("scan", self.root)
        self.assertNotIn("\x1b", first.stderr)
        aux.write_text('{"widgets":[1]}')
        updated = json.loads(self.cmd("scan", self.root).stdout)
        self.assertFalse(updated["cache"]["index_hit"])
        self.assertEqual(updated["findings"][0]["rule"], "linked-count")
        for fmt in ["markdown","sarif","html"]:
            result = self.cmd("scan", self.root, "--format", fmt)
            self.assertIn("linked-count", result.stdout)
            if fmt == "html":
                self.assertIn("<!doctype html>", result.stdout)
                self.assertIn("CodeParity review</title>", result.stdout)
                self.assertIn('id="f1"', result.stdout)
        self.assertNotEqual(self.cmd("review", self.root, "--locale", "fr", check=False).returncode, 0)

    def test_native_case_evidence_and_doc_only_repair(self):
        self.source.write_text('def rank(value): return "top" if value > 7 else "low"\n')
        guide = self.root / "README.md"
        guide.write_text('[Rank](limit.py#L1): `rank(7)` returns `"top"`.\n')
        (self.root / "test_rank.py").write_text(
            'from limit import rank\ndef test_rank():\n    assert rank(7) == "low"\n')
        args = ("scan", self.root)
        item, = json.loads(self.cmd(*args).stdout)["findings"]
        self.assertEqual(item["rule"], "python-case-result")
        self.assertEqual({e["path"] for e in item["evidence"]}, {"README.md", "limit.py", "test_rank.py"})
        self.assertTrue(json.loads(self.cmd(*args).stdout)["cache"]["index_hit"])
        guide.write_text(guide.read_text().replace("top", "low"))
        fixed = json.loads(self.cmd(*args).stdout)
        self.assertFalse(fixed["cache"]["index_hit"])
        self.assertFalse(fixed["findings"])
        self.assertEqual(fixed["coverage"]["comparisons"],
                         {"doc-line-reference": 1, "doc-link-missing": 1, "python-case-result": 1})

    def test_link_and_scope_cache_tracks_non_source_files(self):
        self.source.write_text("def ok(count): return count >= 10\n")
        (self.root / "README.md").write_text("[Logo](static/logo.svg)\n")
        rules = self.root / ".cursor/rules"
        rules.mkdir(parents=True)
        (rules / "assets.mdc").write_text("---\nglobs: 'static/**/*.svg'\n---\n")
        (self.root / "CLAUDE.md").write_text("Use pnpm.\n")
        args = ("scan", self.root)
        before = json.loads(self.cmd(*args).stdout)
        self.assertCountEqual([r["rule"] for r in before["findings"]],
                              ["doc-link-missing", "agent-empty-glob"])
        self.assertTrue(json.loads(self.cmd(*args).stdout)["cache"]["index_hit"])
        (self.root / "static").mkdir()
        (self.root / "static/logo.svg").write_text("<svg/>")
        (self.root / "yarn.lock").write_text("lock contents are not evidence")
        after = json.loads(self.cmd(*args).stdout)
        self.assertFalse(after["cache"]["index_hit"])
        self.assertEqual([r["rule"] for r in after["findings"]], ["agent-lockfile"])

    def test_deleted_target_in_unchanged_guide(self):
        self.git("init", "-q")
        (self.root / "README.md").write_text("[Setup](setup.md)\n")
        guide = self.root / "setup.md"
        guide.write_text("# Setup\n")
        base = self.commit()
        guide.unlink()
        tip = self.commit()
        report = json.loads(self.cmd("scan", self.root, "--base", base, "--head", tip).stdout)
        item, = report["findings"]
        self.assertEqual(item["rule"], "doc-link-missing")
        self.assertEqual(item["evidence"][1]["revision"], base)

    def test_native_test_diagnostics_and_mise_cache(self):
        self.source.write_text("")
        (self.root / "GUIDE.md").write_text("- `mise run verify` - SDK tests (via tox)\n")
        config = self.root / "mise.toml"
        config.write_text('[tasks.verify]\nrun = "nox -s unit"\n')
        test = self.root / "count_test.go"
        test.write_text('package counts\nimport "testing"\nfunc TestItems(t *testing.T) {\n'
                        ' if n != 4 { t.Errorf("expected 7, got %d", n) }\n}\n')
        args = ("scan", self.root)
        report = json.loads(self.cmd(*args).stdout)
        self.assertEqual({f["rule"] for f in report["findings"]}, {"go-test-diagnostic", "mise-test-runner"})
        self.assertTrue(json.loads(self.cmd(*args).stdout)["cache"]["index_hit"])
        config.write_text('[tasks.verify]\nrun = "tox -e unit"\n')
        changed = json.loads(self.cmd(*args).stdout)
        self.assertFalse(changed["cache"]["index_hit"])
        self.assertEqual([f["rule"] for f in changed["findings"]], ["go-test-diagnostic"])
        test.write_text(test.read_text().replace("expected 7", "expected 4"))
        self.assertFalse(json.loads(self.cmd(*args).stdout)["findings"])

    def test_scan_refreshes_documented_defaults(self):
        src = ('def read(*, limit=4):\n    """Read rows.\n\n'
               '    Args:\n        limit (int): Maximum rows. Defaults to 8.\n    """\n')
        self.source.write_text(src)
        args = ["scan", self.root]
        result = json.loads(self.cmd(*args).stdout)
        item, = result["findings"]
        self.assertEqual(item["rule"], "comment-param-default")
        self.assertEqual([ref["line"] for ref in item["evidence"]], [5, 1])
        self.source.write_text(src.replace("limit=4", "limit=8"))
        repaired = json.loads(self.cmd(*args).stdout)
        self.assertFalse(repaired["cache"]["index_hit"])
        self.assertEqual(repaired["findings"], [])

    def test_native_flag_help_and_example_after_rename(self):
        self.source.write_text('def fetch(limit=8):\n    """Fetch.\n    >>> fetch(size=8)\n    """\n')
        go = self.root / "app.go"
        go.write_text('package main\nimport "flag"\nvar n = flag.Int("n", 8, "rows (default 6)")\n')
        args = ["scan", self.root]
        report = json.loads(self.cmd(*args).stdout)
        self.assertEqual({item["rule"] for item in report["findings"]},
                         {"go-help-default", "doc-example-keyword"})
        go.write_text(go.read_text().replace("default 6", "default 8"))
        revised = json.loads(self.cmd(*args).stdout)
        self.assertFalse(revised["cache"]["index_hit"])
        self.assertEqual([f["rule"] for f in revised["findings"]], ["doc-example-keyword"])

    def test_compared_example_lines_count_once_even_with_multiple_checks(self):
        self.source.write_text('def fetch(limit=8):\n    """Fetch.\n    >>> fetch(limit=8)\n    """\n')
        (self.root / "README.md").write_text("[Fetch](limit.py#L1)\n")
        result = self.health()
        self.assertEqual(result["coverage"]["comparisons"]["doc-example-keyword"], 1)
        self.assertEqual(result["coverage"]["comparisons"]["doc-example-arguments"], 1)
        self.assertEqual(result["health"]["metrics"]["contracts"]["matched"], 1)
        self.source.write_text(self.source.read_text().replace(">>> fetch(limit=8)", ">>> fetch(1, 2)"))
        broken = self.health()
        self.assertEqual([item["rule"] for item in broken["findings"]], ["doc-example-arguments"])
        self.assertEqual(broken["health"]["metrics"]["contracts"]["matched"], 1)

    def test_idle_server_and_missing_accelerator(self):
        self.cmd("mcp", "--root", self.root, stdin='{"jsonrpc":"2.0","id":1,"method":"ping"}\n')
        self.assertFalse(self.home.exists())
        result = self.cmd("review", self.root, "--memory-mib", "0")
        self.assertEqual(json.loads(result.stdout)["analysis"]["status"], "unavailable")
        self.assertFalse((self.home / "models").exists())

    def test_file_grouping_without_comment_candidates(self):
        self.source.write_text('import argparse\np = argparse.ArgumentParser()\n'
                               'p.add_argument("--a", default=3, help="(default 1)")\n'
                               'p.add_argument("--b", default=3, help="(default 1)")\n')
        args = ["review", self.root, "--memory-mib", "0"]
        result = json.loads(self.cmd(*args).stdout)
        self.assertEqual(result["analysis"]["eligible"], 0)
        self.assertEqual(result["analysis"]["reason"], "no eligible evidence pairs")
        self.assertNotIn("final_review", result)
        self.assertFalse((self.home / "models").exists())
        file, = result["file_groups"]
        self.assertEqual(file["path"], "limit.py")
        scenario, = file["scenarios"]
        self.assertEqual(scenario, {"ids": ["f1", "f2"], "kind": "review", "rule": "cli-help-default"})
        self.assertEqual(self.health()["file_groups"], result["file_groups"])
        self.assertNotEqual(self.cmd(*args, "--merge-limit", "0", check=False).returncode, 0)
        self.source.write_text(self.source.read_text() +
                               'def ok(n):\n    """Returns true when n is at least 10."""\n    return n > 10\n')
        scan = self.health()
        self.assertEqual(len(scan["file_groups"]), 1)
        self.assertEqual(len(scan["file_groups"][0]["scenarios"]), 2)
        text = self.cmd("scan", self.root, "--format", "text").stdout
        self.assertEqual(text.count("limit.py"), 1)
        self.assertEqual(text.count("cli-help-default"), 1)
        self.assertIn("<module>/--a", text)
        self.assertIn("comment-return-boundary", text)
        full = self.cmd("scan", self.root, "--full").stdout
        self.assertEqual(full.count("  Next step  "), 2)
        self.assertEqual(full.count("cli-help-default"), 1)
        for i in range(1, 4):
            self.assertEqual(full.count(f"[ ] s1-f{i} "), 1)
        html = self.cmd("scan", self.root, "--format", "html").stdout
        self.assertEqual(html.count("limit.py"), 1)
        self.assertEqual(html.count("cli-help-default"), 1)
        sarif = json.loads(self.cmd("scan", self.root, "--format", "sarif").stdout)["runs"][0]
        self.assertEqual(len(sarif["results"]), 3)
        self.assertEqual(sarif["properties"]["file_groups"], scan["file_groups"])

    def test_cross_file_rules_share_cli_mcp_and_cache_invalidation(self):
        self.source.write_text("def check(n):\n    return n > 5\n")
        (self.root / "README.md").write_text(
            "In `limit.py`, `check` returns true for at least 5 items.\n"
            "| Option | Default |\n| -jobs | 2 |\n")
        go = self.root / "tool.go"
        go.write_text('package main\nimport "flag"\nvar n = flag.Int("jobs", 8, "workers")\n')
        args = ["scan", self.root]
        first = json.loads(self.cmd(*args).stdout)
        self.assertEqual(first["analysis"]["eligible"], 1)
        item, = first["findings"]
        self.assertEqual(item["rule"], "go-flag-default")
        self.assertEqual([e["path"] for e in item["evidence"]], ["README.md", "tool.go"])
        cli = self.cmd("scan", self.root, "--changed", "tool.go")
        self.assertEqual(json.loads(cli.stdout)["findings"], [item])
        request = dict(id=1, jsonrpc="2.0", method="tools/call",
                       params=dict(name="review_repository", arguments={}))
        initialize = dict(id=0, jsonrpc="2.0", method="initialize", params={"protocolVersion": "2025-06-18"})
        ready = dict(jsonrpc="2.0", method="notifications/initialized")

        def mcp():
            stdin = "".join(json.dumps(req)+"\n" for req in (initialize, ready, request))
            response = self.cmd("mcp", "--root", self.root, "--quick", stdin=stdin)
            return json.loads(response.stdout.splitlines()[-1])["result"]["structuredContent"]

        cached = mcp()
        self.assertTrue(cached["cache"]["index_hit"])
        self.assertEqual(cached["findings"], [item])
        go.write_text(go.read_text().replace(", 8,", ", 2,"))
        fixed = mcp()
        self.assertFalse(fixed["cache"]["index_hit"])
        self.assertFalse(fixed["findings"])


if __name__ == "__main__":
    unittest.main()
