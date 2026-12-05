"""List the public firmware catalog, or explicitly install selected firmware IDs."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from urllib.parse import urljoin, urlparse

BASE = "https://play.thefirmwarehub.com/"
LIMIT = 64 * 1024 * 1024


def fetch(url, limit):
    data = subprocess.check_output(["/usr/bin/curl", "-q", "-fsS", "--max-time", "60",
                                    "--max-filesize", str(limit), url])
    if len(data) > limit:
        raise ValueError(f"Download exceeded the size limit: {url}")
    return data


catalog = {row["id"]: row for row in json.loads(fetch(BASE + "firmware/index.json", 2 * 1024 * 1024))}
if len(sys.argv) == 1:
    for name, row in catalog.items():
        print(name, row.get("version", ""), row.get("license") or "license unknown", sep="\t")
    sys.exit(0)
if len(sys.argv) < 3:
    sys.exit("Usage: hub-import.py /path/to/fm1-desktop FIRMWARE_ID [FIRMWARE_ID ...]")
binary = Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory(prefix="fm1-hub-") as scratch:
    for name in sys.argv[2:]:
        if not re.fullmatch(r"[a-zA-Z0-9_-]+", name) or name not in catalog:
            sys.exit(f"Unknown firmware ID {name}")
        row = catalog[name]
        license_name = row.get("license")
        if not license_name or license_name.lower() == "unknown":
            sys.exit(f"Download {name} from its author after checking its license")
        url = urljoin(BASE, row["file"])
        parsed = urlparse(url)
        if parsed.scheme != "https" or parsed.netloc != "play.thefirmwarehub.com":
            sys.exit(f"Unexpected firmware download origin for {name}")
        wasm = fetch(url, LIMIT)
        print(name, row.get("version"), license_name, hashlib.sha256(wasm).hexdigest(), flush=True)
        path = Path(scratch) / f"{name}.wasm"
        path.write_bytes(wasm)
        subprocess.run([str(binary), "import", str(path)], check=True)
