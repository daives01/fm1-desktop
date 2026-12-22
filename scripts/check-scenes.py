"""Check the keyed scene tree at each library interaction."""
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])


def nodes(value):
    if isinstance(value, dict):
        yield value
        for child in value.values():
            yield from nodes(child)
    elif isinstance(value, list):
        for child in value:
            yield from nodes(child)


for index, expected in enumerate(("Firmware loaded", "Stopped", "Firmware loaded")):
    path = root / f"scene.{index}.json"
    tree = json.loads(path.read_text())
    all_nodes = list(nodes(tree))
    assert any(node.get("key") == "display" for node in all_nodes), path
    assert any(node.get("text") == expected for node in all_nodes), (path, expected)
print("Blood scene → switch → stop → restart verified")
