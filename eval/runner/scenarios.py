"""Generated stale Python defaults and matched repairs, scored separately from real edits."""
import argparse
from collections import Counter
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from datasets import DEFAULT_LIMIT, digest
from measure import audit
from run import save, versions


STYLES = {
    "sphinx": ":param {name}: Setting. Defaults to {doc}.",
    "sphinx-typed": ":param {kind} {name}: Default value is {doc}.",
    "sphinx-wrapped": ":param {name}: Setting.\n        Defaults to {doc}.",
    "google": "Args:\n        {name} ({kind}): Setting. Default: {doc}.",
    "google-typed": "Args:\n        {name} ({kind}, default={doc}): Setting.",
    "google-markup": "Args:\n        {name} (`{kind}`, defaults to `{doc}`): Setting.",
    "google-wrapped": "Arguments:\n        {name}: Setting.\n            Defaults to {doc}.",
    "numpy": "Parameters\n    ----------\n    {name} : {kind}, default={doc}",
    "numpy-wrapped": "Parameters\n    ----------\n    {name} : {kind}\n        Defaults to {doc}.",
    "keyword": "Keyword Arguments:\n        {name}: Setting (default {doc}).",
}
SIGNATURES = ["{arg}", "*, {arg}", "source, {arg}", "{arg}, /", "*items, {arg}", "{arg}, **options"]
VALUES = [("limit", "int", "20", "10"), ("offset", "int", "-1", "0"),
          ("ratio", "float", "0.25", "0.5"), ("enabled", "bool", "False", "True"),
          ("mode", "str", "'json'", "'csv'")]


def cases():
    for style, template in STYLES.items():
        for i, signature in enumerate(SIGNATURES):
            for name, kind, actual, stale in VALUES:
                sig = signature.format(arg=f"{name}: {kind} = {actual}")
                prefix = f'def apply({sig}):\n    """Apply.\n    '
                docs = [template.format(name=name, kind=kind, doc=value) for value in (stale, actual)]
                yield dict(id=f"{style}/{i}/{name}", line=3+template.count("\n"),
                           sources=[prefix + doc + '\n    """\n    pass\n' for doc in docs])


def grade(root, case):
    path = root / "example.py"

    def matches(item):
        return (item["rule"] == "comment-param-default"
                and {(e["role"], e["line"]) for e in item["evidence"] if e["path"] == path.name}
                == {("implementation", 1), ("comment", case["line"])})

    results = []
    for source in case["sources"]:
        path.write_text(source)
        report = audit(root)
        if not report["complete"] or report["coverage"]["files"].get(".py") != 1:
            return "incomplete"
        results.append(report)
    old, repaired = results
    if repaired["findings"]:
        return "false_alarm"
    if not any(map(matches, old["findings"])):
        return "miss"
    if not any(map(matches, repaired["links"])):
        return "unverified_repair"
    return "cleared"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--limit", type=int, default=DEFAULT_LIMIT)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.limit <= 0:
        parser.error("Use a positive limit")
    selected = sorted(cases(), key=lambda c: digest(c["id"].encode()))[:args.limit]
    start = time.perf_counter()
    with TemporaryDirectory() as folder:
        results = {c["id"]: grade(Path(folder), c) for c in selected}
    counts = Counter(results.values())
    elapsed = round(time.perf_counter()-start, 3)
    print(f"Generated default repairs {counts['cleared']}/{len(selected)} in {elapsed}s", dict(counts))
    if args.output:
        save(args.output, dict(schema="scenarios/1", selection=digest(json.dumps(selected).encode()),
                               versions=versions(), seconds=elapsed, summary=counts, results=results))
    return int(counts["cleared"] != len(selected))


if __name__ == "__main__":
    raise SystemExit(main())
