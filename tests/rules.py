"""Check the source conventions, event documentation and package version."""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
docs = (ROOT / "docs/DEBUGGING.md").read_text()
events = set()
for folder in ("blood", "au-blood", "au-blood/host", "web", "web/ui"):
    for path in (ROOT / folder).glob("*.blood"):
        if not path.is_file():
            continue
        code = path.read_text()
        events.update(re.findall(r'(?:\bt\.emit\(|\bapp_event\(home,\s*)"([a-z_]+)"', code))
        safety = False
        for number, line in enumerate(code.splitlines(), 1):
            line = line.lstrip()
            comment = line.startswith(("//", "/*"))
            safety = comment and (safety or line.startswith("// SAFETY:"))
            if comment and not safety:
                raise SystemExit(f"{path}:{number} Only // SAFETY: comments are allowed")
missing = sorted(event for event in events if f"| `{event}` |" not in docs)
if len(events) < 16 or missing:
    raise SystemExit(f"Check the event schema in docs/DEBUGGING.md. Missing {missing}")
package = (ROOT / "blood/package.blood").read_text()
version = re.search(r'version:\s*"([\d.]+)"', package).group(1)
if f'pub const VERSION: str = "{version}"' not in (ROOT / "blood/background.blood").read_text():
    raise SystemExit("Keep the application and package versions in sync")
print(f"Version {version}, source conventions and {len(events)} event kinds verified")
