"""Offline development benchmark for the same rule engine as codeparity scan."""
import argparse
from datetime import datetime, timezone
import tomllib
import json
from pathlib import Path
import sys
import time

from datasets import DEFAULT_LIMIT, FIXTURES, HERE, ROOT, SUITES, digest
from measure import measure
from prepare import checksum, prepare


def versions():
    sources = [
        *sorted((ROOT / "src").rglob("*.rs")),
        HERE / "native.rs", ROOT / "Cargo.lock",
        *sorted(HERE.glob("*.py")), FIXTURES / "checks.json",
    ]
    manifest = {str(p.relative_to(ROOT)): checksum(p) for p in sources
                if not p.name.startswith("test_")}
    return dict(python=sys.version.split()[0], code=digest(json.dumps(manifest).encode()),
                packages={pkg["name"]: pkg["version"] for pkg in
                          tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
                          if pkg["name"].startswith("tree-sitter")})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", choices=SUITES, action="append", help="repeat to combine suites")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--limit", type=int, default=DEFAULT_LIMIT, help="cases per suite (default %(default)s)")
    group.add_argument("--full", action="store_true", help="all development rows")
    parser.add_argument("--jobs", type=int, default=4, help="concurrent workers")
    parser.add_argument("--fetch", action="store_true", help="download missing sources before running")
    parser.add_argument("--prepare-only", action="store_true", help="verify the selected inputs and exit")
    parser.add_argument("--strict", action="store_true", help="fail on any skipped or incomplete case")
    parser.add_argument("--output", type=Path, help="local JSON report (default .local/eval/<timestamp>.json)")
    parser.add_argument("--summary", type=Path, help="also save an aggregate baseline without file details")
    parser.add_argument("--review", type=Path, help="write edited-line candidates with source links as Markdown")
    parser.add_argument("--require-fixes", action="store_true", help="fail if any selected target fails to clear")
    parser.add_argument("--require-checks", action="store_true", help="require all selected paired checks to pass")
    parser.add_argument("--compare", type=Path, help="compare with a previous run of the same selection")
    args = parser.parse_args()
    if args.limit < 1 or not 1 <= args.jobs <= 16:
        parser.error("Use a positive limit and 1 to 16 workers")
    if args.require_fixes and (args.prepare_only or (args.suite and "fixes" not in args.suite)):
        parser.error("--require-fixes requires a scan including the fixes suite")
    if args.require_checks and args.prepare_only:
        parser.error("--require-checks requires a scan")
    started = time.perf_counter()
    selected, sizes = prepare(dict.fromkeys(args.suite or SUITES), None if args.full else args.limit,
                              args.fetch, min(6, args.jobs))
    print(f"Prepared {sum(map(len, selected.values()))} cases in {time.perf_counter()-started:.2f}s", flush=True)
    if args.prepare_only:
        return int(args.strict and any("skip" in c for rows in selected.values() for c in rows))
    prepared = time.perf_counter()
    selection = digest(json.dumps(selected, sort_keys=True).encode())
    previous = None
    if args.compare:
        previous = json.loads(args.compare.read_text())
        if previous.get("schema") != "eval/1" or previous.get("selection") != selection:
            parser.error("different cases, revisions or checksums in reference report")
    scan_start = time.perf_counter()
    summary, details = measure(selected, sizes, args.jobs)
    finished = time.perf_counter()
    now = datetime.now(timezone.utc)
    report = dict(schema="eval/1", timestamp=now.isoformat(), selection=selection, versions=versions(),
                  jobs=args.jobs, prepare_seconds=round(prepared-started, 3),
                  scan_seconds=round(finished-scan_start, 3), seconds=round(finished-started, 3),
                  summary=summary, details=details)
    if "fixes" in summary:
        fixes = summary["fixes"]["fixes"]
        print(f"Targeted fixes cleared {list(fixes.values()).count('cleared')}/{len(fixes)}")
        for repo, status in fixes.items():
            print(f"  {repo}  {status}")
    checks = {f"{suite}/{key}": v for suite, row in summary.items() for key, v in row["checks"].items()}
    passed = sum(v == "passed" for v in checks.values())
    if checks or args.require_checks:
        print(f"Paired development checks passed {passed}/{len(checks)}")
        for key, status in checks.items():
            if status != "passed":
                print(f"  {key}  {status}")
    if previous:
        for suite, row in summary.items():
            old = previous["summary"][suite]
            metrics = ("complete", "compared", "flagged", "touched", "compared_on_edit", "gone_on_edit")
            print(suite, *[f"{k} {row[k]-old[k]:+}" for k in metrics if k in old])
            for repo, status in row.get("fixes", {}).items():
                if old["fixes"][repo] != status:
                    print(f"  {repo}  {old['fixes'][repo]} -> {status}")
        print(f"Scan time change {report['scan_seconds']-previous['scan_seconds']:+.2f}s")
    dest = args.output or ROOT / ".local/eval" / now.strftime("%Y%m%dT%H%M%S%fZ.json")
    save(dest, report)
    if args.summary:
        save(args.summary, {k: v for k, v in report.items() if k != "details"})
    if args.review:
        args.review.parent.mkdir(exist_ok=True, parents=True)
        with args.review.open("x") as out:
            out.write(review_list(details))
    print(f"Scan {report['scan_seconds']:.2f}s, total {report['seconds']:.2f}s. Report {dest}")
    if args.require_checks and (not checks or passed != len(checks)):
        return 1
    if args.require_fixes and any(status != "cleared" for status in summary["fixes"]["fixes"].values()):
        return 1
    return int(any(not r["complete"] or (args.strict and r["complete"] != r["selected"])
                   or ("fixes" in r and r["incomplete"]) for r in summary.values()))


def review_list(details):
    """Only exploratory cases with the same finding both touched and gone."""
    lines = ["# Changes to inspect", "",
             "These findings cite an edited line and disappear in the next snapshot. "
             "Check whether the revision fixes a mismatch, changes behavior or removes the code.", ""]
    for suite, rows in details.items():
        for row in rows:
            case, result = row["case"], row["result"]
            if "target" in case or not result.get("gone_on_edit"):
                continue
            old, new = [case[s][0]["url"].removeprefix("https://raw.githubusercontent.com/").split("/", 3)
                        for s in ("before", "after")]
            owner, repo, sha, path = old
            base = f"https://github.com/{owner}/{repo}"
            lines.extend([f"## {suite} · {case['id']} · {owner}/{repo}", "",
                          f"[Revision]({base}/commit/{new[2]}) · [After]({base}/blob/{new[2]}/{path})", ""])
            for finding in result["scans"]["before"]["findings"]:
                if finding["fingerprint"] in result["gone_on_edit"]:
                    refs = [f"[L{e['line']}]({base}/blob/{sha}/{path}#L{e['line']})"
                            for e in finding["evidence"]]
                    lines.extend([" ".join(refs), "", "    " + " ".join(finding["message"].split()), ""])
    return "\n".join(lines)


def save(dest, report):
    dest.parent.mkdir(exist_ok=True, parents=True)
    with dest.open("x") as out:
        json.dump(report, out, indent=2)
        out.write("\n")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, RuntimeError) as exc:
        sys.exit(f"Eval failed: {exc}")
