"""Reproducible, read-only scan benchmark. Requires Python 3.10+.

Without --root, use an isolated temporary corpus. JSON contains no file names.
Run on an idle machine. The first result of each variant is a warm-up.
"""
from __future__ import annotations
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import tempfile


def create_tree(root: Path, count: int, fanout: int, empty: bool) -> None:
    def make(start: int) -> None:
        folder = root / f"set-{start // fanout:06d}"
        folder.mkdir()
        for i in range(start, min(start + fanout, count)):
            (folder / f"sample-{i:08d}.dat").write_bytes(b"" if empty else i.to_bytes(8, "little"))

    with concurrent.futures.ThreadPoolExecutor(max_workers=min(4, os.cpu_count() or 1)) as pool:
        list(pool.map(make, range(0, count, fanout)))


def measure(cli: Path, root: Path, runs: int, workers: int, portable: bool) -> dict:
    command = [str(cli.resolve()), "--repeat", str(runs + 1), "--workers", str(workers)]
    if portable:
        command.append("--portable")
    command.extend(["--", str(root.resolve())])
    output = subprocess.check_output(command, text=True)
    results = [json.loads(line) for line in output.splitlines()]
    if len(results) != runs + 1 or any(r["errors"] for r in results):
        raise RuntimeError("Incomplete scan. Use an unchanging, readable fixture.")
    seconds = [r["scanMs"] for r in results[1:]]
    row = results[-1]
    return {
        "mode": "portable" if portable else "native",
        "workers": row["workers"],
        "automatic": workers == 0,
        "files": row["files"],
        "folders": row["folders"],
        "bytes": row["logicalBytes"],
        "medianMs": round(median(seconds), 3),
        "samplesMs": [round(x, 3) for x in seconds],
        "indexBytes": row["indexBytes"],
        "peakResidentBytes": row.get("peakResidentBytes"),
        "entriesPerSecond": round((row["files"] + row["folders"]) * 1000 / median(seconds)),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, default=Path("target/release/lumadisk-cli" + (".exe" if os.name == "nt" else "")))
    parser.add_argument("--root", type=Path, help="Existing directory. Never modified.")
    parser.add_argument("--files", type=int, default=20000)
    parser.add_argument("--fanout", type=int, default=200)
    parser.add_argument("--empty", action="store_true", help="Use empty files to measure metadata only")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--workers", type=int, nargs="+", default=[1, 4, 8])
    parser.add_argument("--compare", action="store_true", help="Also benchmark per-file metadata on Windows")
    args = parser.parse_args()
    if not args.cli.is_file():
        parser.error(f"CLI binary not found at {args.cli}. Build lumadisk-core in release mode first.")
    if not 1 <= args.runs <= 99 or min(args.files, args.fanout) < 1:
        parser.error("Counts must be positive and runs cannot exceed 99")
    if min(args.workers) < 0 or max(args.workers) > 32:
        parser.error("Workers must be between 0 (automatic) and 32")
    with tempfile.TemporaryDirectory(prefix="lumadisk-bench-") as tmp:
        root = args.root or Path(tmp)
        if not args.root:
            create_tree(root, args.files, args.fanout, args.empty)
        expected = None
        for mode in ([False, True] if args.compare else [False]):
            for workers in args.workers:
                r = measure(args.cli, root, args.runs, workers, mode)
                signature = (r["files"], r["folders"], r["bytes"])
                if expected and expected != signature:
                    raise RuntimeError("Results changed during the benchmark")
                expected = signature
                print(json.dumps(r), flush=True)


if __name__ == "__main__":
    main()
