"""Measure the shipped audit engine in workers. Each revision has an isolated root."""
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from difflib import SequenceMatcher
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from datasets import FIXTURES
from prepare import BLOBS

from native import audit

def scan(files, keep_links=False):
    with TemporaryDirectory() as folder:
        root = Path(folder)
        for entry in files:
            path = root / entry["path"]
            if not path.resolve().is_relative_to(root.resolve()):
                raise ValueError("Path outside evaluation directory")
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("xb") as out:
                out.write((BLOBS / entry["sha256"]).read_bytes())
        result = audit(root)
    coverage = result["coverage"]
    errors = result["errors"]
    if not errors and sum(coverage["files"].values()) != len(files):
        errors.append({"error": "not all selected files indexed"})
    findings = [{k: f[k] for k in ("rule", "fingerprint", "evidence", "message")} for f in result["findings"]]
    link_lines = {e["line"] for link in result["links"] for e in link["evidence"]}
    return dict(errors=errors, comparisons=coverage["comparisons"], findings=findings,
                links=result["links"] if keep_links else [],
                comments=sum(coverage["comments"].values()), link_lines=link_lines)


def matches(finding, target):
    lines = {e["line"] for e in finding["evidence"] if e["path"] == target["path"]}
    return finding["rule"] == target["rule"] and {target["line"], target["implementation"]} <= lines


def changed_lines(case):
    """Each paired snapshot contains a single file. Pure insertions have no old line."""
    old, new = [(BLOBS / case[s][0]["sha256"]).read_bytes().splitlines()
                for s in ("before", "after")]
    changed = set()
    for op, start, stop, _, _ in SequenceMatcher(None, old, new).get_opcodes():
        if op in ("delete", "replace"):
            changed.update(range(start + 1, stop + 1))
    return changed


def check_pair(check, case, scans):
    """Require evidence at both sites on both revisions, even for quiet controls."""
    expectations = {"persistent": (True, True), "coordinated": (False, False), "repair": (True, False)}
    for side, expected in zip(("before", "after"), expectations[check["kind"]]):
        target = check[side]
        file, = case[side]
        if file["path"] != check["path"] or file["sha256"] != target["sha256"]:
            return "source_changed"
        def exact(item):
            sites = {(e["role"], e["line"]) for e in item["evidence"] if e["path"] == check["path"]}
            return item["rule"] == check["rule"] and {
                ("comment", target["line"]), ("implementation", target["implementation"])} <= sites
        alert = any(map(exact, scans[side]["findings"]))
        linked = any(map(exact, scans[side]["links"]))
        if (alert, linked) != (expected, not expected):
            return f"{side}_mismatch"
    return "passed"


def evaluate(case, checks=()):
    if "skip" in case:
        return dict(status="skipped", reason=case["skip"])
    start = time.perf_counter()
    scans = {side: scan(case[side], bool(checks)) for side in ("before", "after") if side in case}
    if checks and not any(s["errors"] for s in scans.values()):
        verdicts = [check_pair(c, case, scans) for c in checks]
    else:
        verdicts = []
    for scan_result in scans.values():
        scan_result.pop("links")
    links = {side: scan_result.pop("link_lines") for side, scan_result in scans.items()}
    result = dict(scans=scans, seconds=round(time.perf_counter() - start, 5))
    if verdicts:
        result["checks"] = verdicts
    if any(s["errors"] for s in scans.values()):
        return dict(result, status="incomplete")
    before = scans["before"]["findings"]
    if "after" in scans:
        after = scans["after"]["findings"]
        remaining = {f["fingerprint"] for f in after}
        changed = changed_lines(case) if before or links["before"] else set()
        result["touched"] = [f["fingerprint"] for f in before
                             if any(e["line"] in changed for e in f["evidence"])]
        result["compared_on_edit"] = bool(result["touched"] or links["before"] & changed)
        result["gone_on_edit"] = sorted(set(result["touched"]) - remaining)
        result["disappeared"] = sum(f["fingerprint"] not in remaining for f in before)
        if "target" in case:
            target = case["target"]
            hits = [f for f in before if matches(f, target)]
            persists = any(f["fingerprint"] in remaining for f in hits) or any(
                matches(f, target) for f in after)
            result["verdict"] = "miss" if not hits else "persisted" if persists else "cleared"
    return dict(result, status="complete", seconds=round(time.perf_counter() - start, 5))


def summarize(cases, results):
    complete = [r for r in results if r["status"] == "complete"]
    summary = dict(selected=len(cases), complete=len(complete),
                   skipped=sum(r["status"] == "skipped" for r in results),
                   incomplete=sum(r["status"] == "incomplete" for r in results),
                   compared=sum(any(sum(s["comparisons"].values()) for s in r["scans"].values())
                                for r in complete),
                   flagged=sum(bool(r["scans"]["before"]["findings"]) for r in complete),
                   touched=sum(bool(r.get("touched")) for r in complete),
                   compared_on_edit=sum(r.get("compared_on_edit", False) for r in complete),
                   gone_on_edit=sum(bool(r.get("gone_on_edit")) for r in complete),
                   disappeared=sum(r.get("disappeared", 0) for r in complete),
                   comparisons=Counter(), alerts=Counter())
    for result in complete:
        for scan_result in result["scans"].values():
            summary["comparisons"].update(scan_result["comparisons"])
        summary["alerts"].update(f["rule"] for f in result["scans"]["before"]["findings"])
    if "target" in cases[0]:
        summary["fixes"] = {c["id"]: r.get("verdict", r["status"]) for c, r in zip(cases, results)}
    if "outcome" in cases[0]:
        summary["outcomes"] = {}
        for label in ("patch", "abstain"):
            subset = [r for c, r in zip(cases, results) if c["outcome"] == label]
            done = [r for r in subset if r["status"] == "complete"]
            summary["outcomes"][label] = dict(selected=len(subset), complete=len(done),
                                              flagged=sum(bool(r["scans"]["before"]["findings"])
                                                          for r in done))
    return summary


def measure(selected, sizes, jobs):
    summaries, details = {}, {}
    checks = json.loads((FIXTURES / "checks.json").read_text())
    print("suite          total  sample  done  skip  error  compared  flagged  touched  gone   wall")
    with ProcessPoolExecutor(max_workers=jobs) as pool:
        for suite, cases in selected.items():
            start = time.perf_counter()
            targets = [[t for t in checks if t["suite"] == suite and t["id"] == c["id"]] for c in cases]
            results = list(pool.map(evaluate, cases, targets))
            row = summarize(cases, results)
            row["checks"] = {
                f"{t['kind']}/{t['id']}/{t['before']['line']}": r["checks"][i] if "checks" in r else r["status"]
                for group, r in zip(targets, results) for i, t in enumerate(group)}
            row.update(total=sizes[suite], seconds=round(time.perf_counter() - start, 3))
            summaries[suite] = row
            details[suite] = [dict(case=c, result=r) for c, r in zip(cases, results)]
            changed = row["touched"] if suite != "dogbench" else "-"
            print(f"{suite:13} {row['total']:6} {row['selected']:7} {row['complete']:5} "
                  f"{row['skipped']:5} {row['incomplete']:6} {row['compared']:9} "
                  f"{row['flagged']:8} {changed:>8} {row['gone_on_edit'] if suite != 'dogbench' else '-':>5} "
                  f"{row['seconds']:6.2f}s", flush=True)
    return summaries, details
