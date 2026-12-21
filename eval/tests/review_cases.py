"""Generated stress tests only. Keep expectations out of model inputs."""
import json
import sys


def cases():
    doc = "At exactly 10 items, allowed returns true."
    for op, code in (("<=", "aligned"), ("<", "conflict")):
        for check, test in (("assertTrue(allowed(10));", "supports"),
                            ("assertFalse(allowed(10));", "contradicts"),
                            ("assertTrue(allowed(9));", "unknown"),
                            ("allowed(10); assertTrue(ready());", "unknown")):
            yield doc, f"boolean allowed(int n) {{ return n {op} 10; }}", check, code, test
    doc = "When frozen is true, read returns null."
    for ret, code in (("null", "aligned"), ('"ok"', "conflict"), ("fallback()", "unknown")):
        for check, test in (("assertNull(read(true));", "supports"),
                            ("assertNotNull(read(true));", "contradicts"),
                            ("assertNotNull(read(false));", "unknown")):
            yield doc, 'String read(boolean frozen) { if(frozen) return '+ret+'; return "ok"; }', check, code, test
    yield doc, "String read(boolean frozen) { return cache.get(frozen); }", "", "unknown", "unknown"


if __name__ == "__main__":
    if len(sys.argv)==1:
        print(json.dumps([dict(document=d,implementation=c,tests=t) for d,c,t,_,_ in cases()]))
    else:
        rows = json.load(open(sys.argv[1]))["assessments"]
        scores = [0,0,0]
        for i, (row, (_,_,_,c,t)) in enumerate(zip(rows,cases(),strict=True)):
            assert row["review_index"] == i
            result = row["suggestion"]
            a = result.get("implementation")==c
            b = result.get("assertion")==t
            scores = [x+y for x,y in zip(scores,[a,b,a and b])]
            if not (a and b):
                print(i,c,t,result)
        print("implementation assertion joint total", *scores, len(rows))
