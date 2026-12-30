"""Score two blind readings of preselected rule sites against frozen CLI reports."""
import argparse
import json
from collections import Counter
from pathlib import Path


def read_labels(sheet):
    if sheet.get("cohort") != "independent" or not isinstance(sheet.get("reviewer"), str) or not sheet["reviewer"].strip():
        raise ValueError("Expected an independent review with a reviewer ID")
    labels = {}
    for row in sheet["sites"]:
        key = tuple(row[k] for k in ("source_id", "revision", "license", "path", "rule", "line"))
        if (any(not isinstance(x, str) or not x.strip() for x in key[:-1])
                or type(key[-1]) is not int or key[-1] <= 0 or key in labels):
            raise ValueError("Missing or duplicate source site")
        label = row.get("label") or "unknown"
        if label not in {"yes", "no", "unknown"}:
            raise ValueError("Expected yes, no or unknown")
        labels[key] = label
    return labels


def score(left, right, predictions):
    first, second = read_labels(left), read_labels(right)
    if left["reviewer"].strip().casefold() == right["reviewer"].strip().casefold() or not first or first.keys() != second.keys():
        raise ValueError("Two distinct reviewers must cover the same nonempty sample")
    counts = Counter(tp=0, fp=0, fn=0, tn=0, unknown=0)
    for site, answer in first.items():
        if answer == "unknown" or answer != second[site] or site not in predictions:
            counts["unknown"] += 1
        elif predictions[site]:
            counts["tp" if answer == "yes" else "fp"] += 1
        else:
            counts["fn" if answer == "yes" else "tn"] += 1
    def ratio(other):
        total = counts["tp"] + counts[other]
        return counts["tp"] / total if total else None
    return dict(counts=counts, precision=ratio("fp"), recall=ratio("fn"))


def predictions(manifest, sites):
    reports = {}
    engine = None
    for source in json.loads(manifest.read_text()):
        key = tuple(source[k] for k in ("source_id", "revision", "license"))
        if source.get("cohort") != "independent" or key in reports:
            raise ValueError("Expected unique independent sources")
        report = json.loads((manifest.parent / source["report"]).read_text())
        if (report.get("schema") != "review/1" or report.get("complete") is not True
                or report.get("filtered") is not False or report.get("scope")
                or report.get("tracked_only") or report.get("dismissed") or not report.get("engine")):
            raise ValueError("Use a complete unfiltered working-tree report")
        if engine is not None and engine != report["engine"]:
            raise ValueError("Mixed scanner versions")
        engine = report["engine"]
        # An absent alert is meaningful only on a file confirmed in scope.
        indexed = set(source.get("indexed_paths", []))
        alerts = {(e["path"], f["rule"], e["line"])
                  for f in report["findings"] for e in f["evidence"] if "revision" not in e}
        reports[key] = indexed, alerts
    return {s: s[3:] in reports[s[:3]][1] for s in sites
            if s[:3] in reports and s[3] in reports[s[:3]][0]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("manifest", "left", "right"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    left, right = [json.loads(p.read_text()) for p in (args.left, args.right)]
    result = score(left, right, predictions(args.manifest, read_labels(left)))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
