"""Sync the public Web Player's WASM catalog to the private desktop library."""
import argparse
import fcntl
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
from urllib.parse import urljoin, urlparse

BASE = "https://play.thefirmwarehub.com/"
INDEX = BASE + "firmware/index.json"
LIMIT = 64 * 1024 * 1024
ROOT = Path(__file__).resolve().parents[1]


def asset_url(value):
    url = urljoin(BASE, value)
    parts = urlparse(url)
    if (
        parts.scheme != "https"
        or parts.netloc != urlparse(BASE).netloc
        or not parts.path.startswith("/firmware/")
        or not parts.path.endswith(".wasm")
    ):
        raise ValueError(f"Unexpected Web Player asset URL: {value}")
    return url


def fetch(url, limit):
    data = subprocess.check_output(
        ["/usr/bin/curl", "-q", "--fail", "--silent", "--show-error",
         "--proto", "=https", "--connect-timeout", "10", "--max-time", "90",
         "--retry", "2", "--max-filesize", str(limit), url]
    )
    if len(data) > limit:
        raise ValueError(f"Download exceeded {limit} bytes: {url}")
    return data


def rows(entries, locked):
    seen = set()
    for entry in entries:
        key = entry["id"]
        if not re.fullmatch(r"[a-zA-Z0-9_-]{1,70}", key) or key.casefold() in seen:
            raise ValueError(f"Unsafe or duplicate firmware ID: {key}")
        seen.add(key.casefold())
        row = dict(id=key, url=asset_url(entry["url" if locked else "file"]))
        for name in ("name", "version", "author", "license"):
            if entry.get(name) is not None:
                row[name] = entry[name]
        if locked:
            if not re.fullmatch(r"[0-9a-f]{64}", entry["sha256"]):
                raise ValueError(f"Invalid SHA-256: {key}")
            row.update(sha256=entry["sha256"], bytes=entry["bytes"])
        yield row


def materialize(row, objects):
    expected = row.get("sha256")
    if expected:
        cached = objects / f"{expected}.wasm"
        if cached.is_file():
            data = cached.read_bytes()
            if len(data) == row["bytes"] and sha256(data).hexdigest() == expected:
                return row
    data = fetch(row["url"], LIMIT)
    digest = sha256(data).hexdigest()
    if data[:8] != b"\0asm\x01\0\0\0":
        raise ValueError(f"{row['id']}: expected a WASM module")
    if expected and (expected != digest or row["bytes"] != len(data)):
        raise ValueError(f"{row['id']}: upstream bytes differ from the lock. Run a live sync to refresh.")
    with tempfile.NamedTemporaryFile(dir=objects, delete=False) as part:
        staged = Path(part.name)
        try:
            part.write(data)
            part.close()
            staged.replace(objects / f"{digest}.wasm")
        finally:
            staged.unlink(missing_ok=True)
    return dict(row, sha256=digest, bytes=len(data))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--live", action="store_true", help="fetch today's catalog and refresh every asset")
    mode.add_argument("--lock", type=Path, default=ROOT / "catalog/web-player.lock.json")
    parser.add_argument("--write-lock", type=Path, help="save source URLs, provenance and hashes after a live sync")
    parser.add_argument("--jobs", type=int, choices=range(1, 17), default=8, metavar="1–16")
    args = parser.parse_args()
    if args.write_lock and not args.live:
        parser.error("--write-lock requires --live")
    home = Path(os.environ.get("FM1_HOME") or Path.home() / "Library/Application Support/FM-1 Desktop")
    home = home.expanduser().resolve()
    cache = home / "HubCache"
    objects = cache / "objects"
    objects.mkdir(parents=True, exist_ok=True)
    listing = home / "HubFirmware"
    if listing.exists() and not listing.is_symlink():
        raise ValueError(f"Sync expects a managed symlink at {listing}; found a regular file or directory")
    if args.live:
        index = fetch(INDEX, 2 * 1024 * 1024)
        entries = list(rows(json.loads(index), False))
        date = time.strftime("%Y-%m-%d", time.gmtime())
    else:
        lock = json.loads(args.lock.read_text())
        if lock["schema"] != 1 or lock["index"] != INDEX:
            raise ValueError("Expected Web Player lock schema 1")
        date = lock["date_utc"]
        entries = list(rows(lock["firmware"], True))
    if not entries:
        raise ValueError("Empty Web Player catalog")
    print(f"Checking {len(entries)} Web Player firmware assets…", flush=True)
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        assets = list(pool.map(lambda row: materialize(row, objects), entries))

    lock = dict(schema=1, date_utc=date, index=INDEX, firmware=assets)
    manifest = json.dumps(lock, ensure_ascii=False, indent=2) + "\n"
    release = cache / ("release-" + sha256(manifest.encode()).hexdigest()[:24])
    with (cache / "publish.lock").open("a") as publish_lock:
        fcntl.flock(publish_lock, fcntl.LOCK_EX)
        if listing.exists() and not listing.is_symlink():
            raise ValueError(f"Sync expects a managed symlink at {listing}; found a regular file or directory")
        with tempfile.TemporaryDirectory(prefix="staging-", dir=cache) as tmp:
            stage = Path(tmp)
            if not release.exists():
                snapshot = stage / "snapshot"
                snapshot.mkdir()
                for asset in assets:
                    digest = asset["sha256"]
                    (snapshot / f"{asset['id']}-{digest[:12]}.wasm").symlink_to(f"../objects/{digest}.wasm")
                (snapshot / "catalog.json").write_text(manifest)
                snapshot.replace(release)
            pointer = stage / "pointer"
            pointer.symlink_to(release.relative_to(home), target_is_directory=True)
            pointer.replace(listing)
    if args.write_lock:
        args.write_lock.parent.mkdir(parents=True, exist_ok=True)
        args.write_lock.write_text(manifest)
    total = sum(row["bytes"] for row in assets)
    print(f"Synced {len(assets)} firmware entries ({total:,} bytes) to {listing}")


if __name__ == "__main__":
    main()
