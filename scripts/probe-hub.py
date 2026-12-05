"""Boot each installed Web Player firmware in an isolated process and report failures."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--jobs", type=int, default=4, choices=range(1, 9), metavar="1–8")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    home = Path(os.environ.get("FM1_HOME") or Path.home() / "Library/Application Support/FM-1 Desktop")
    snapshot = (home / "HubFirmware").resolve(strict=True)
    catalog = json.loads((snapshot / "catalog.json").read_text())

    def probe(row):
        key = row["id"]
        path = snapshot / f"{key}-{row['sha256'][:12]}.wasm"
        try:
            process = subprocess.run(
                [str(binary), "probe", str(path)], capture_output=True, text=True, timeout=45
            )
        except subprocess.TimeoutExpired:
            return key, "45 s timeout"
        return key, (process.stderr.strip() or f"exit {process.returncode}") if process.returncode else None

    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        results = list(pool.map(probe, catalog["firmware"]))
    failures = [(key, error) for key, error in results if error is not None]
    for key, error in failures:
        print(f"{key}: {error}")
    print(f"{len(results) - len(failures)}/{len(results)} booted, drew a frame, and ran an audio block")
    return bool(failures)


if __name__ == "__main__":
    raise SystemExit(main())
