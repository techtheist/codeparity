"""Build local development sets and a blinded cross-language review queue."""
import argparse
import csv
import hashlib
import io
import json
import subprocess
import tempfile
import zipfile
from collections import Counter, defaultdict
from itertools import combinations
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RAW = ROOT / "data/raw"
OUT = ROOT / "data/processed"
SOURCES = json.loads(Path(__file__).with_name("sources.json").read_text())
LANG = dict(arabic="ar", bengali="bn", english="en", finnish="fi", indonesian="id",
            korean="ko", russian="ru", swahili="sw", telugu="te")


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def check(path, expected):
    if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
        raise ValueError(f"Checksum mismatch for {path}")


def verify(fetch=False):
    for name, spec in SOURCES.items():
        path = RAW / name
        if fetch and not path.exists():
            path.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
                part = Path(tmp) / "download"
                subprocess.run(["curl", "-fsSL", "--retry", "2", "--proto", "=https",
                                "-o", str(part), spec["url"]], check=True)
                check(part, spec["sha256"])
                part.replace(path)
        check(path, spec["sha256"])


def write(name, rows):
    path = OUT / (name + ".jsonl")
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8") as f:
        for row in rows:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")


def exact(text, start, end, mention):
    return bool(mention) and 0 <= start < end <= len(text) and text[start:end] == mention


def vote_tier(yes, no):
    if yes < 2 or yes <= no:
        return "hold"
    if no:
        return "split_vote"
    return "unanimous_3plus" if yes >= 3 else "two_only"


def relations():
    for name in sorted(SOURCES):
        if not name.startswith("redfm/"):
            continue
        with (RAW / name).open(encoding="utf-8") as f:
            for line in f:
                d = json.loads(line)
                lang = d["lan"]
                if name != f"redfm/dev.{lang}.jsonl":
                    raise ValueError(name)
                for i, t in enumerate(d["relations"]):
                    tier = vote_tier(t["answer_true"], t["answer_false"])
                    fields = {}
                    for role in ("subject", "object"):
                        item = t[role]
                        lo, hi = item["boundaries"]
                        if not exact(d["text"], lo, hi, item["surfaceform"]):
                            tier = "invalid_span"
                        fields[role] = dict(uri=item["uri"], text=item["surfaceform"],
                                            start=lo, end=hi)
                    yield dict(id=f"redfm/{lang}/{d['docid']}/{i}", lang=lang,
                               family="redfm/" + d["uri"], title=d["title"], passage=d["text"],
                               predicate=t["predicate"]["uri"], relation=t["predicate"]["surfaceform"],
                               yes=t["answer_true"], no=t["answer_false"], tier=tier, **fields)


def locate(context, answer, start):
    if exact(context, start, start + len(answer), answer):
        return "exact", start
    pos = context.find(answer)
    if not answer or pos < 0:
        return "missing", None
    if context.find(answer, pos + 1) != -1:
        return "ambiguous", None
    return "unique_repair", pos


def questions(offsets):
    import pyarrow.parquet as pq
    for d in pq.read_table(RAW / "tydi/dev.parquet").to_pylist():
        lang = LANG[d["id"].split("-")[0]]
        a = d["answers"]
        answers = []
        for t, start in zip(a["text"], a["answer_start"], strict=True):
            status, pos = locate(d["context"], t, start)
            offsets[status] += 1
            answers.append(dict(text=t, supplied=start, start=pos, status=status))
        kinds = {x["status"] for x in answers}
        tier = ("exact" if kinds == {"exact"} else
                "repaired" if kinds and kinds <= {"exact", "unique_repair"} else "hold")
        yield dict(id="tydi/" + d["id"], lang=lang, title=d["title"],
                   family=f"tydi/{lang}/" + digest(d["title"]), tier=tier, question=d["question"],
                   context=d["context"], answers=answers)


def nli():
    with zipfile.ZipFile(RAW / "xnli/XNLI-1.0.zip") as z:
        with io.TextIOWrapper(z.open("XNLI-1.0/xnli.dev.tsv"), encoding="utf-8") as f:
            for r in csv.DictReader(f, delimiter="\t", quoting=csv.QUOTE_NONE):
                votes = [r[f"label{i}"] for i in range(1, 6)]
                yield dict(id=f"xnli/{r['language']}/{r['pairID']}", lang=r["language"],
                           family="xnli/" + r["promptID"], pair=r["pairID"], genre=r["genre"],
                           premise=r["sentence1"], hypothesis=r["sentence2"], label=r["gold_label"],
                           reference_votes=votes, tier=f"{votes.count(r['gold_label'])}_agree")


def candidates(rows):
    groups = defaultdict(list)
    for r in rows:
        if r["tier"] == "unanimous_3plus":
            groups[r["subject"]["uri"], r["predicate"]].append(r)
    for (entity, prop), group in sorted(groups.items()):
        for a, b in combinations(group, 2):
            if a["lang"] == b["lang"]:
                continue
            yield dict(id=digest(a["id"] + "|" + b["id"])[:20], subject=entity, predicate=prop,
                       left=a["id"], right=b["id"], same_object=a["object"]["uri"] == b["object"]["uri"],
                       families=sorted({a["family"], b["family"]}), verdict=None)


def review(rows, pairs, limit=12):
    index = {r["id"]: r for r in rows}
    chosen = []
    seen = set()
    # A review sample, deliberately enriched for different objects. Exclude two worked examples.
    for match in (False, True):
        n = 0
        for pair in sorted(pairs, key=lambda x: x["id"]):
            key = (pair["subject"], pair["predicate"])
            if (pair["same_object"] != match or key in seen or
                    key in {("Q55", "P36"), ("Q59781", "P57")}):
                continue
            seen.add(key)
            n += 1
            chosen.append(pair)
            if n == limit:
                break
    for p in sorted(chosen, key=lambda x: digest(x["id"])):
        row = dict(id=p["id"], property=index[p["left"]]["relation"])
        for side in ("left", "right"):
            r = index[p[side]]
            row[side] = dict(lang=r["lang"], passage=r["passage"], subject=r["subject"]["text"],
                             object=r["object"]["text"], supported=None, evidence=None)
        yield dict(**row, same_subject=None, scope_overlap=None, exclusive=None, verdict=None, reason=None)


def summarize(rows):
    if len({r["id"] for r in rows}) != len(rows):
        raise ValueError("Duplicate IDs")
    return dict(rows=len(rows), families=len({r["family"] for r in rows}),
                languages=Counter(r["lang"] for r in rows), tiers=Counter(r["tier"] for r in rows))


def build():
    offsets = Counter()
    rel, qa, xn = list(relations()), list(questions(offsets)), list(nli())
    pairs = list(candidates(rel))
    audit = list(review(rel, pairs))
    report = dict(redfm=summarize(rel), tydi=summarize(qa), xnli=summarize(xn))
    report["languages"] = sorted(set().union(*(r["languages"] for r in report.values())))
    report["redfm"].update(documents=len({r["id"].rsplit("/", 1)[0] for r in rel}),
                           properties=len({r["predicate"] for r in rel}))
    report["tydi"]["answer_offsets"] = offsets
    report["xnli"].update(pairs=len({r["pair"] for r in xn}), genres=Counter(r["genre"] for r in xn),
                          labels=Counter(r["label"] for r in xn))
    report["review"] = dict(pairs=len(pairs), same_object=sum(p["same_object"] for p in pairs),
                            different_object=sum(not p["same_object"] for p in pairs),
                            groups=len({(p["subject"], p["predicate"]) for p in pairs}),
                            different_groups=len({(p["subject"], p["predicate"]) for p in pairs
                                                  if not p["same_object"]}), sample=len(audit))
    write("redfm/relations", rel)
    write("redfm/pairs", pairs)
    write("redfm/review-template", audit)
    write("tydi/questions", qa)
    write("xnli-noncommercial/dev", xn)
    report_path = OUT / "inventory.json"
    report_path.parent.mkdir(exist_ok=True)
    report_path.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    print(report_path.read_text())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["fetch", "verify", "build"])
    args = parser.parse_args()
    verify(fetch=args.action == "fetch")
    if args.action == "build":
        build()
    else:
        print(f"Verified {len(SOURCES)} source files.")
