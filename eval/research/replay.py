"""Read-only diagnostics on saved stress scores and the REDFM candidate index."""

import csv
import json
from collections import Counter, defaultdict
from pathlib import Path
from statistics import mean

ROOT = Path(__file__).resolve().parents[2]


def scores(filename):
    with (Path(__file__).with_name(filename)).open(encoding="utf-8", newline="") as f:
        yield from csv.DictReader(f, delimiter="\t")


def option_order():
    rows = list(scores("typed.tsv"))
    gold = [r["binding"] == "true" for r in rows]
    first = [float(r["yes_first_score"]) for r in rows]
    last = [float(r["yes_last_score"]) for r in rows]
    stable = [i for i, (a, b) in enumerate(zip(first, last, strict=True))
              if (a >= 0.5) == (b >= 0.5)]
    print(f"\nBinary choices, {len(rows)} total, {len(rows) - len(stable)} flips")

    def report(label, values, indices):
        correct = sum((values[i] >= 0.5) == gold[i] for i in indices)
        print(f"{label}: {correct}/{len(indices)} correct, {len(rows)-len(indices)} deferred")

    for label, values in [("yes first", first), ("yes last", last),
                          ("mean", list(map(mean, zip(first, last, strict=True))))]:
        report(label, values, range(len(rows)))
        ranked = sorted(range(len(rows)), key=lambda i: abs(values[i] - 0.5), reverse=True)
        report(label + " at matched coverage", values, ranked[:len(stable)])
    report("agree only", first, stable)


def contradiction():
    models = defaultdict(list)
    for row in scores("probe.tsv"):
        models[row["model"]].append((row["expected"], (float(row["forward"]),
                                                        float(row["backward"]))))
    for model, rows in models.items():
        print(f"\n{model} totals", dict(Counter(label for label, _ in rows)))
        for agg in (max, mean, min):
            flagged = Counter(label for label, pair in rows if agg(pair) >= 0.80)
            print(agg.__name__, "flagged at 0.80", dict(flagged))
        # Largest inclusive cutoff retaining every conflict on these same cases.
        ceiling = min(max(pair) for label, pair in rows if label == "conflict")
        unavoidable = Counter(label for label, pair in rows
                              if label != "conflict" and max(pair) >= ceiling)
        print(f"max at weakest conflict ({ceiling:.6f}) also flags", dict(unavoidable))


def reuse():
    path = ROOT / "data/processed/redfm/pairs.jsonl"
    with path.open(encoding="utf-8") as f:
        pairs = list(map(json.loads, f))
    for name, rows in [("all", pairs), ("different IDs", [p for p in pairs if not p["same_object"]])]:
        sides = Counter(p[key] for p in rows for key in ("left", "right"))
        passages = {sid.rsplit("/", 1)[0] for sid in sides}
        print(f"\n{name}: {len(rows)} pairs, {sides.total()} sides, {len(sides)} distinct, "
              f"{len(passages)} passages, {1 - len(sides)/sides.total():.1%} reusable")


if __name__ == "__main__":
    option_order()
    contradiction()
    reuse()
