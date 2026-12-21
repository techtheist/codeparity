"""Replay pinned repository contradictions. Only --fetch enables downloads."""
import argparse
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import time

from datasets import FIXTURES, ROOT
from run import versions, save
from measure import audit

MANIFEST = FIXTURES / "repositories.json"


def external_cache(path):
    cache = path.expanduser().resolve()
    if cache.is_relative_to(ROOT):
        raise ValueError("The repository cache must be outside this checkout")
    cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    return cache


def verify(archive, expected):
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for {archive.name}")


def prepare(entry, cache, fetch):
    archive = cache / (entry["commit"] + ".tar.gz")
    if archive.is_file():
        verify(archive, entry["sha256"])
    elif fetch:
        url = f"https://codeload.github.com/{entry['repo']}/tar.gz/{entry['commit']}"
        with tempfile.TemporaryDirectory(dir=cache) as stage:
            download = Path(stage) / "source.tar.gz"
            subprocess.run(["curl", "-q", "--fail", "--silent", "--show-error", "--retry", "2",
                            "--max-time", "240", "--output", str(download), url], check=True)
            verify(download, entry["sha256"])
            download.replace(archive)
    else:
        raise FileNotFoundError(f"Missing {archive}. Run with --fetch first.")
    return archive


def extract(archive, folder, entry, package=False):
    prefix = entry["repo"].split("/")[1] + "-" + entry["commit"]
    with tarfile.open(archive, "r:gz") as bundle:
        for member in bundle:
            name = Path(member.name)
            if not name.parts or name.parts[0] != prefix or ".." in name.parts:
                raise ValueError("Unexpected path in archive")
            if package:
                relative = Path(*name.parts[1:])
                if ("__tests__" in relative.parts or not any(relative.is_relative_to(Path(entry["package"]) / d)
                                                            for d in ("src", "docs"))):
                    continue
            if member.isfile():
                bundle.extract(member, folder, filter="data")
    return Path(folder) / prefix


def validate_sites(root, targets):
    lengths = {}
    for target in targets:
        for group in target["sites"]:
            for ref in group:
                path, line = ref.rsplit(":", 1)
                if path not in lengths:
                    lengths[path] = len((root / path).read_bytes().splitlines())
                if not 1 <= int(line) <= lengths[path]:
                    raise ValueError(f"Invalid target location {ref}")


def matches(target, finding):
    refs = {f"{e['path']}:{e['line']}" for e in finding["evidence"]}
    text = f"{finding['subject']} {finding.get('message', '')}"
    text = re.sub(r"\b(\d+)\s+(seconds?|minutes?)\b", lambda m: m[1] + m[2][0], text, flags=re.I)
    return (all(refs.intersection(group) for group in target["sites"]) and
            all(re.search(r"(?<!\w)" + re.escape(term) + r"(?!\w)", text, re.I)
                for term in target["terms"]))


def score(targets, report):
    rows = []
    for target in targets:
        hits = [f for f in report["findings"] if matches(target, f)]
        verdict = "miss"
        if hits:
            verdict = "hit" if any(f["kind"] == "disagreement" for f in hits) else "review"
        rows.append(dict(id=target["id"], verdict=verdict if report["complete"] else "incomplete",
                         matches=[f["fingerprint"] for f in hits]))
    return rows


def signal_target(case):
    claim, implementation = case["lines"]
    target = case.get("implementation_path", case["path"])
    sites = [[f"{case['path']}:{claim}"], [f"{target}:{implementation}"]]
    sites.extend([f"{case['path']}:{n}"] for n in case.get("also", []))
    return dict(sites=sites, terms=case.get("terms", []))


def signal_evidence(case, item):
    target = signal_target(case)
    if item["subject"] != case["subject"] or not matches(target, item):
        return False
    roles = [{e["role"] for e in item["evidence"] if f"{e['path']}:{e['line']}" in group}
             for group in target["sites"][:2]]
    return len(roles[0] | roles[1]) >= 2


def score_signals(cases, report):
    rows = []
    for case in cases:
        path = case["path"]
        claim, implementation = case["lines"]
        expected = case["expected"]
        candidates = [f for f in report["findings"] if f["rule"] == case["rule"]]
        if expected == "quiet":
            # Silence does not count if the parser lost the attachment.
            attached = any(n["path"] == path and n["line"] <= claim <= n["end_line"]
                           and n["target"] and n["target"]["line"] == implementation
                           for n in report.get("comment_map", []))
            hits = [f for f in candidates if any(e["path"] == path and e["line"] == claim
                                                 for e in f["evidence"])]
            passed = attached and not hits
        elif expected == "agreement":
            hits = [f for f in candidates if any(e["path"] == path and e["line"] == claim
                                                 for e in f["evidence"])]
            passed = not hits and any(link["rule"] == case["rule"] and signal_evidence(case, link)
                                      for link in report.get("links", []))
        else:
            hits = [f for f in candidates if f["kind"] == expected and signal_evidence(case, f)]
            passed = bool(hits)
        rows.append(dict(id=case["id"], expected=expected, passed=report["complete"] and passed,
                         matches=[f["fingerprint"] for f in hits]))
    return rows


def scan(entry, cache, fetch, package):
    start = time.perf_counter()
    archive = prepare(entry, cache, fetch)
    with tempfile.TemporaryDirectory(dir=cache) as folder:
        root = extract(archive, folder, entry, package)
        cases = entry.get("v01", {}).get("cases", [])
        validate_sites(root, entry["targets"] + [signal_target(c) for c in cases])
        ready = time.perf_counter()
        base = audit(root, comments="v01" in entry)
        eligible = base.get("eligible")
        stop = time.perf_counter()
        result = dict(repo=entry["repo"], commit=entry["commit"], scan_seconds=round(stop-ready, 3),
                      setup_seconds=round(ready-start, 3), coverage=base["coverage"],
                      errors=base["errors"], findings=base["findings"],
                      baseline=score(entry["targets"], base))
        if "v01" in entry:
            result["signals"] = score_signals(cases, base)
            result["eligible"] = eligible
        return result


def main():
    entries = json.loads(MANIFEST.read_text())
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", action="append", choices=[e["repo"].split("/")[1] for e in entries])
    parser.add_argument("--jobs", type=int, choices=range(1, 7), default=3)
    parser.add_argument("--cache", type=Path, default=Path(tempfile.gettempdir()) / "codeparity-repositories")
    parser.add_argument("--fetch", action="store_true")
    parser.add_argument("--v01", action="store_true", help="require the v0.1 targets and reviewed controls")
    parser.add_argument("--trial", action="store_true", help="legacy alias, these checks now run in production")
    parser.add_argument("--package", action="store_true", help="scan the defined package src and docs without __tests__")
    parser.add_argument("--require-covered", action="store_true", help="fail if a target has neither a hit nor a review")
    parser.add_argument("--require-all", action="store_true", help="fail on any miss or review in the selected mode")
    parser.add_argument("--output", type=Path, help="new JSON file, default .local/eval/repositories-<time>.json")
    args = parser.parse_args()
    if args.trial:
        print("--trial is now the default production scan.", file=sys.stderr)
    dest = args.output or ROOT / ".local/eval" / f"repositories-{time.time_ns()}.json"
    if dest.exists():
        parser.error(f"Output already exists: {dest}")
    try:
        cache = external_cache(args.cache)
    except (OSError, ValueError) as exc:
        parser.error(str(exc))
    selected = [e for e in entries if (e["repo"].split("/")[1] in args.repo if args.repo
                                      else bool(e.get("package")) == args.package)]
    if args.package and any(not e.get("package") for e in selected):
        parser.error("--package requires a defined package in the manifest")
    if args.v01:
        goals = json.loads((FIXTURES / "signals-v01.json").read_text())
        for entry in selected:
            goal = goals.get(entry["repo"], {})
            if (goal.get("commit") != entry["commit"]
                    or set(goal["original"]) != {t["id"] for t in entry["targets"]}
                    or bool(entry.get("package")) != args.package):
                parser.error(f"v0.1 snapshot, scope or targets differ for {entry['repo']}")
            entry["v01"] = goal
    scope = "package-src-docs" if args.package else "repository"
    print(f"Scope {scope}")
    print(f"Archive cache {cache}", flush=True)
    start = time.perf_counter()
    results = []
    with ProcessPoolExecutor(max_workers=args.jobs) as pool:
        jobs = [(e, pool.submit(scan, e, cache, args.fetch, args.package)) for e in selected]
        for entry, job in jobs:
            try:
                result = job.result()
            except (OSError, ValueError, tarfile.TarError, subprocess.CalledProcessError) as exc:
                print(f"{entry['repo']} incomplete — {exc}", file=sys.stderr)
                rows = [dict(id=t["id"], verdict="incomplete") for t in entry["targets"]]
                result = dict(repo=entry["repo"], commit=entry["commit"], errors=[str(exc)], baseline=rows)
            results.append(result)
    elapsed = round(time.perf_counter()-start, 3)
    counts = Counter()
    for result in results:
        rows = result["baseline"]
        counts.update(r["verdict"] for r in rows)
        labels = ", ".join(f"{r['id']} {r['verdict']}" for r in rows)
        print(f"{result['repo']} — {labels}")
    summary = {"baseline": {key: counts[key] for key in ("hit", "review", "miss", "incomplete")}}
    print(f"Production {counts['hit']}/{counts.total()} hits, {counts['review']} review leads, "
          f"{counts['miss']} misses, {counts['incomplete']} incomplete")
    failures = []
    if args.v01:
        passed = Counter()
        for entry, result in zip(selected, results, strict=True):
            goal = entry["v01"]
            for row in result["baseline"]:
                if row["verdict"] not in {"hit", goal["original"][row["id"]]}:
                    failures.append(row["id"])
            by_id = {row["id"]: row for row in result.get("signals", [])}
            for case in goal.get("cases", []):
                if by_id.get(case["id"], {}).get("passed"):
                    passed[case["expected"]] += 1
                else:
                    failures.append(case["id"])
        eligible = sum(r.get("eligible", 0) for r in results)
        summary["v01"] = dict(additional_passes=passed, failures=failures, eligible=eligible)
        print(f"Eligible review pairs {eligible} (no inference)")
        print(f"v0.1 additional checks passed: {passed['disagreement']} direct, {passed['review']} review, "
              f"{passed['quiet']} quiet, {passed['agreement']} agreements. "
              f"Regressions: {', '.join(failures) or 'none'}")
    report = dict(schema="repository-eval/1", versions=versions(), seconds=elapsed, jobs=args.jobs,
                  scope=scope, selection=selected, summary=summary, results=results)
    save(dest, report)
    print(f"Wall time {elapsed}s. Report {dest}")
    return int(bool(failures or counts["incomplete"]) or (args.require_all and counts["hit"] != counts.total())
               or (args.require_covered and counts["miss"] > 0))


if __name__ == "__main__":
    sys.exit(main())
