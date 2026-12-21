"""Return verified GLiNER spans for a JSON array of sentences on stdin."""
import contextlib
import json
import os
from pathlib import Path
import sys

SCHEMA = {"behavior": [
    "condition::str::The triggering event, state or precondition under which this rule applies",
    "outcome::str::The expected result or action, including negation and exceptions"
]}


def span(text, start, end, confidence=None):
    while start < end and text[start] in " \t,;:":
        start += 1
    while end > start and text[end-1] in " \t,;:.":
        end -= 1
    if start >= end:
        return None
    return dict(text=text[start:end], start=start, end=end, confidence=confidence)


def learned(texts, path):
    os.environ.update(HF_HUB_OFFLINE="1",TOKENIZERS_PARALLELISM="false")
    with contextlib.redirect_stdout(sys.stderr):
        import torch
        from gliner2 import AutoExtractor
        torch.set_num_threads(4)
        model=AutoExtractor.from_pretrained(str(path),local_files_only=True,map_location="cpu")
        model.to("cpu").eval()
        results=[]
        with torch.inference_mode():
            for start in range(0,len(texts),32):
                chunk=texts[start:start+32]
                raw=model.batch_extract_json(chunk,SCHEMA,threshold=0.3,batch_size=4,
                                             include_confidence=True,include_spans=True)
                for text, prediction in zip(chunk,raw,strict=True):
                    rows=[]
                    for row in prediction.get("behavior",[]):
                        fields={}
                        for role in ("condition","outcome"):
                            f=row.get(role) or {}
                            a,b=f.get("start"),f.get("end")
                            valid=(isinstance(a,int) and isinstance(b,int) and 0<=a<b<=len(text)
                                   and text[a:b]==f.get("text"))
                            fields[role]=span(text,a,b,round(f["confidence"],4)) if valid else None
                        if any(fields.values()):
                            rows.append(dict(**fields,source="gliner"))
                    results.append(rows)
                print(f"extract {len(results)}/{len(texts)}",file=sys.stderr,flush=True)
    return results


if __name__ == "__main__":
    model = Path(__file__).resolve().parents[2] / ".local/models/multi"
    if not model.is_dir():
        sys.exit(f"Missing local GLiNER model at {model}")
    json.dump(learned(json.load(sys.stdin), model), sys.stdout, allow_nan=False)
