"""Evaluate frozen, local reference spans and line anchors outside the scanner."""
import argparse
import json
from pathlib import Path
import re


def covers(answer, expected):
    """Require all words, in order, and at least half the predicted tokens relevant."""
    if not expected:
        return answer is None
    if not answer:
        return False
    words=lambda t: re.findall(r"\w+", t.lower())
    pred=words(answer["text"])
    gold=words(expected)
    return len(pred)<=2*len(gold) and any(pred[i:i+len(gold)]==gold for i in range(len(pred)))


def score(reports, ids, anchors, names=("rules","gliner")):
    details=[]
    for (project,file,fragment,code,test),(cond,outcome,c0,c1,t0,t1) in zip(ids,anchors,strict=True):
        doc,=[q for q in reports[project]["claims"] if q["file"].endswith(file) and fragment in q["text"]]
        assert outcome in doc["text"] and (not cond or cond in doc["text"])
        entries={p["source"]:p for p in doc["proposals"]}
        for name in names:
            row=entries.get(name,{})
            for k in ["condition","outcome"]:
                part=row.get(k)
                if part:
                    assert doc["text"][part["start"]:part["end"]]==part["text"]
            a=covers(row.get("condition"),cond)
            b=covers(row.get("outcome"),outcome)
            met={"condition":a if cond else None,"outcome":b,"pair":a and b if cond else None}
            for kind,target,slots in [("code",code,[c0,c1]),("test",test,[t0,t1])]:
                methods=doc["methods"][kind]
                matches=[i for i,m in enumerate(methods) if target and (m["file"]+":"+m["name"]).endswith(target)]
                met[kind]=bool(matches) if target else None
                for field,expected,correct in zip(["condition","outcome"],slots,[a,b]):
                    key=kind+"_"+field
                    if not expected or (field=="condition" and not cond):
                        met[key]=met[key+"_and_span"]=None
                        continue
                    lines={p["line"] for i in matches if row for p in row["evidence"][kind][i][field]}
                    met[key]=bool(lines.intersection(expected))
                    met[key+"_and_span"]=correct and met[key]
            for k in ["code","test"]:
                x=[met[k+"_"+part+"_and_span"] for part in ["condition","outcome"]]
                met[k+"_both"]=all(x) if None not in x else None
            met["all"]=met["code_both"] and met["test_both"] if None not in [met["code_both"],met["test_both"]] else None
            details.append(dict(project=project,fragment=fragment,source=name,metrics=met))
    return details


def main():
    p=argparse.ArgumentParser()
    p.add_argument("ids",type=Path)
    p.add_argument("anchors",type=Path)
    p.add_argument("reports",type=Path)
    p.add_argument("--sources", nargs="+", default=["rules","gliner"])
    opt=p.parse_args()
    ids=json.loads(opt.ids.read_text())
    reports={k:json.loads((opt.reports/(k+".json")).read_text()) for k in sorted(set(r[0] for r in ids))}
    details=score(reports,ids,json.loads(opt.anchors.read_text()),opt.sources)
    totals={}
    for name in opt.sources:
        rows=[d["metrics"] for d in details if d["source"]==name]
        totals[name]={k:[sum(r[k] is True for r in rows),sum(r[k] is not None for r in rows)] for k in rows[0]}
    print(json.dumps(dict(totals=totals,details=details),indent=2))


if __name__=="__main__":
    main()
