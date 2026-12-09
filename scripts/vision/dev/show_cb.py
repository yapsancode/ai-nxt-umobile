"""Print the assistant text + result of a `codebuddy --output-format json` dump (helper for docs/vision.md D3)."""
import json
import sys

d = json.load(open(sys.argv[1], encoding="utf8"))
print([(m.get("type"), m.get("role")) for m in d])
for m in d:
    if m.get("role") == "assistant" or m.get("type") == "result":
        print(json.dumps(m, ensure_ascii=False)[:1200])
