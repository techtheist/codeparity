"""Select historical files without running repository code or benchmark installers."""
import csv
import hashlib
import json
from pathlib import Path
import re
import tarfile
from urllib.parse import quote

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FIXTURES = HERE.parent / "fixtures"
DEFAULT_LIMIT = 300
DATA = ROOT / "data/eval"
RAW = DATA / "raw"
SOURCES = json.loads((FIXTURES / "sources.json").read_text())
SUITES = {"fixes": (), "icpc": ("icpc.csv",), "codoc": ("codoc.tgz",),
          "dogbench": ("items.jsonl", "outcomes.jsonl"), "defects4j": ("d4j.tgz",),
          "pybughive": ("pybug.tgz",)}
D4J = {
    "Closure": "google/closure-compiler", "Gson": "google/gson",
    "JacksonCore": "FasterXML/jackson-core", "JacksonDatabind": "FasterXML/jackson-databind",
    "JacksonXml": "FasterXML/jackson-dataformat-xml", "Jsoup": "jhy/jsoup",
    "Mockito": "mockito/mockito", "Time": "JodaOrg/joda-time",
    **{key: "apache/commons-" + key.lower() for key in
       ("Cli", "Codec", "Collections", "Compress", "Csv", "JxPath", "Lang", "Math")},
}
CODE = (".java", ".py", ".rs", ".ts", ".js", ".mjs")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def source(repo, revision, path):
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", repo) or ".." in repo.split("/"):
        raise ValueError("Invalid repository")
    if not re.fullmatch(r"[a-fA-F0-9]{40}\^?", revision):
        raise ValueError("Expected a commit SHA")
    if not path or any(p in ("", ".", "..") for p in path.split("/")) or "\\" in path:
        raise ValueError("Unsafe repository path")
    url = f"https://raw.githubusercontent.com/{repo}/{quote(revision)}/{quote(path)}"
    return dict(url=url, path=path, expected=None)


def pair(key, repo, old, new, path, **meta):
    return dict(id=key, before=[source(repo, old, path)], after=[source(repo, new, path)], **meta)


def primary(paths):
    """Prefer production files to tests. Preserve upstream order for ties."""
    return min(paths, key=lambda p: bool(re.search(r"(^|/)(tests?/|test_)|Test\.java$", p)), default=None)


def changed_files(patch):
    return re.findall(r"^--- a/(.+)\n\+\+\+ b/\1$", patch, re.MULTILINE)


def icpc_case(row, patch):
    repo, short = row["URL"].removeprefix("https://github.com/").split("/commit/")
    commits = re.findall(r"^From ([0-9a-f]{40}) ", patch, re.MULTILINE)
    if len(commits) != 1 or not commits[0].startswith(short):
        return None
    sha = commits[0]
    path = primary(p for p in changed_files(patch) if p.endswith(CODE))
    if path:
        return pair(row["Id"], repo, sha + "^", sha, path, commit=row["URL"])


def defects():
    revisions, paths = {}, {}
    # Read regular members directly. Never unpack an upstream archive into the checkout.
    with tarfile.open(RAW / "d4j.tgz", "r|gz") as archive:
        for member in archive:
            parts = member.name.split("/")
            if not member.isfile() or parts[1:3] != ["framework", "projects"]:
                continue
            project = parts[3]
            if parts[-1] == "active-bugs.csv":
                data = archive.extractfile(member).read().decode()
                for row in csv.DictReader(data.splitlines()):
                    revisions[project, row["bug.id"]] = row
            elif parts[-1].endswith(".src.patch"):
                data = archive.extractfile(member).read().decode(errors="replace")
                paths[project, parts[-1].split(".")[0]] = primary(changed_files(data))
    for (project, bid), row in revisions.items():
        key = f"{project}-{bid}"
        path = paths.get((project, bid))
        if path and project in D4J:
            yield pair(key, D4J[project], row["revision.id.buggy"], row["revision.id.fixed"], path)
        else:
            yield dict(id=key, skip="no Git revision or modified path")


def dogbench():
    labels = {r["instance_id"]: r["expected_outcome"]
              for r in map(json.loads, (RAW / "outcomes.jsonl").read_text().splitlines())}
    for row in map(json.loads, (RAW / "items.jsonl").read_text().splitlines()):
        key = row["instance_id"]
        code, docs = row["code"], row["docs"]
        files = []
        if code:
            path = primary(p for p in code["paths"] if p.endswith(CODE))
            if path:
                files.append(source(code["repo_url"].removeprefix("https://github.com/"),
                                    code["head_sha"], path))
        doc = next((p for p in docs["paths"] if p.endswith(".md")), None)
        if doc or files:
            files.append(source(docs["repo_url"].removeprefix("https://github.com/"),
                                docs["base_sha"], doc or "README.md"))
        yield dict(id=key, outcome=labels[key], before=files) if files else dict(
            id=key, outcome=labels[key], skip="no supported changed file")


def records(suite):
    if suite == "fixes":
        for row in json.loads((FIXTURES / "fixes.json").read_text()):
            case = pair(row["repo"], row["repo"], row["parent"], row["fix"], row["path"],
                        target={k: row[k] for k in ("rule", "line", "implementation", "path")})
            for side in ("before", "after"):
                case[side][0]["expected"] = row[side]
            yield case
    elif suite == "icpc":
        for row in csv.DictReader((RAW / "icpc.csv").read_text().splitlines()):
            yield dict(id=row["Id"], patch=row)
    elif suite == "dogbench":
        yield from dogbench()
    elif suite == "defects4j":
        yield from defects()
    elif suite in ("codoc", "pybughive"):
        codoc = suite == "codoc"
        suffix = "/dataset/train.jsonl" if codoc else "/dataset/pybughive_current.json"
        with tarfile.open(RAW / SUITES[suite][0]) as archive:
            member = next(m for m in archive if m.isfile() and m.name.endswith(suffix))
            stream = archive.extractfile(member)
            if codoc:
                for i, row in enumerate(map(json.loads, stream), 1):
                    old, new = row["version_data"]
                    yield pair(f"train-{i}", row["owner"] + "/" + row["project"],
                               old["commit_sha"], new["commit_sha"], row["file_path"],
                               function=row["function"])
            else:
                for project in json.load(stream):
                    repo = project["username"] + "/" + project["repository"]
                    for issue in project["issues"]:
                        key = f"{repo}#{issue['id']}"
                        commit, = issue["commits"]
                        path = primary(f["filename"] for f in commit["stat"]["files"]
                                       if f["status"] == "modified" and f["filename"].endswith(".py"))
                        if path:
                            yield pair(key, repo, commit["parents"], commit["hash"], path)
                        else:
                            yield dict(id=key, skip="no modified Python file")


def select(suite, limit):
    rows = list(records(suite))
    if not rows or len({r["id"] for r in rows}) != len(rows):
        raise ValueError(f"Invalid or duplicate IDs in {suite}")
    rows.sort(key=lambda r: digest(f"{suite}/{r['id']}".encode()))
    return rows[:limit], len(rows)
