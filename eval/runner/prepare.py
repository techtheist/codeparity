"""Explicit, resumable network setup. Only the benchmark inventories are trusted for URLs."""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
from tempfile import NamedTemporaryFile, TemporaryDirectory

from datasets import DATA, RAW, SOURCES, SUITES, icpc_case, select

BLOBS = DATA / "blobs"
INDEX = DATA / "downloads.json"


def checksum(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def download(url, directory, expected=None, filename=None):
    directory.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=directory) as tmp:
        path = Path(tmp) / "download"
        result = subprocess.run([
            "curl", "-q", "--silent", "--show-error", "--location", "--globoff",
            "--proto", "=https", "--retry", "2", "--connect-timeout", "10",
            "--max-time", "180" if filename else "30", "--max-filesize",
            "250000000" if filename else "8388608", "-o", str(path), "-w", "%{http_code}", url
        ], capture_output=True, text=True)
        if not filename and (result.stdout in ("404", "410", "451") or result.returncode == 63
                             or "Maximum file size exceeded" in result.stderr):
            return "missing"
        if result.returncode or result.stdout != "200":
            raise RuntimeError(f"{url} HTTP {result.stdout} {result.stderr.strip()}")
        sha = checksum(path)
        if expected and sha != expected:
            raise ValueError(f"Checksum mismatch for {url}")
        path.replace(directory / (filename or sha))
        return sha


def cache_files(urls, cache, fetch, jobs):
    def resolve(item):
        url, expected = item
        sha = cache.get(url)
        if sha == "missing" and not fetch and not expected:
            return url, sha
        if sha == "missing":
            sha = None
        if sha and re.fullmatch("[0-9a-f]{64}", sha) and (BLOBS / sha).is_file():
            if (expected and sha != expected) or checksum(BLOBS / sha) != sha:
                raise ValueError(f"Invalid source checksum for {url}")
            return url, sha
        if not fetch:
            raise ValueError("Source files unavailable offline. Run with --fetch for this selection.")
        try:
            return url, download(url, BLOBS, expected or sha)
        except RuntimeError as error:
            # A transient failure should not discard other downloads in a long run.
            return url, error

    if fetch:
        print(f"Checking {len(urls)} sources ({sum(u not in cache for u in urls)} new)", file=sys.stderr)
        DATA.mkdir(exist_ok=True, parents=True)
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        failed = []
        try:
            # Bound outstanding transfers even for a full run. Keep progress on interruption.
            for i, (url, sha) in enumerate(pool.map(resolve, urls.items(), buffersize=jobs * 2), 1):
                if isinstance(sha, RuntimeError):
                    failed.append(sha)
                    if len(failed) >= 20:
                        break
                    continue
                cache[url] = sha
                if fetch and i % 250 == 0:
                    save_index(cache)
                    print(f"  {i}/{len(urls)}", file=sys.stderr)
            if failed:
                raise RuntimeError(f"{len(failed)} transfers failed. Retry --fetch. First: {failed[0]}")
        finally:
            if fetch:
                save_index(cache)


def save_index(cache):
    with NamedTemporaryFile(dir=DATA, mode="w", delete=False) as f:
        json.dump(cache, f, sort_keys=True)
    Path(f.name).replace(INDEX)


def prepare(suites, limit, fetch, jobs):
    cache = json.loads(INDEX.read_text()) if INDEX.exists() else {}
    selected, sizes = {}, {}
    for suite in suites:
        for name in SUITES[suite]:
            meta = SOURCES[name]
            if fetch and not (RAW / name).exists():
                download(meta["url"], RAW, meta["sha256"], name)
            if not (RAW / name).exists():
                raise ValueError(f"Missing {name}. Run with --fetch first.")
            if checksum(RAW / name) != meta["sha256"]:
                raise ValueError(f"Invalid checksum for {name}")
        selected[suite], sizes[suite] = select(suite, limit)

    if "icpc" in selected:
        rows = selected["icpc"]
        urls = {c["patch"]["URL"] + ".patch": None for c in rows}
        if not all(re.fullmatch(r"https://github\.com/[\w.-]+/[\w.-]+/commit/[0-9a-f]+\.patch", u)
                   for u in urls):
            raise ValueError("Unexpected ICPC commit URL")
        cache_files(urls, cache, fetch, jobs)
        for i, case in enumerate(rows):
            sha = cache[case["patch"]["URL"] + ".patch"]
            if sha == "missing":
                case["skip"] = "commit unavailable"
            else:
                patch = (BLOBS / sha).read_text(errors="replace")
                rows[i] = icpc_case(case["patch"], patch) or dict(
                    id=case["id"], skip="no single commit with a supported modified file")
    files = [f for rows in selected.values() for c in rows for side in ("before", "after")
             for f in c.get(side, [])]
    cache_files({f["url"]: f["expected"] for f in files}, cache, fetch, jobs)
    for rows in selected.values():
        for case in rows:
            for side in ("before", "after"):
                for file in case.get(side, []):
                    file["sha256"] = cache[file["url"]]
                    if file["sha256"] == "missing":
                        if file["expected"]:
                            raise ValueError(f"Missing fix source {file['url']}")
                        case["skip"] = "source unavailable"
    return selected, sizes
