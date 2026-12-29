"""Make App Intents metadata stable without reordering UI lists."""
import json


def encode(data):
    # Top-level enum declarations are looked up by identifier. Their case
    # lists, action parameters and summaries must keep the source order.
    if "enums" in data:
        data["enums"].sort(key=lambda item: item["identifier"])
    for action in data.get("actions", {}).values():
        for parameter in action.get("parameters", []):
            values = parameter.get("typeSpecificMetadata")
            if not isinstance(values, list) or len(values) < 2:
                continue
            # Xcode emits a dictionary as alternating keys and values.
            # Leave unknown formats alone, including repeated keys.
            keys = values[::2]
            if (len(values) % 2 or not all(isinstance(k, str) for k in keys)
                    or len(set(keys)) != len(keys)
                    or not all(isinstance(v, dict) for v in values[1::2])):
                continue
            pairs = sorted(zip(keys, values[1::2], strict=True))
            parameter["typeSpecificMetadata"] = [v for pair in pairs for v in pair]
    return json.dumps(data, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode() + b"\n"


def stabilize(directory):
    for name in ("extract.actionsdata", "version.json"):
        path = directory / name
        if path.is_file():
            path.write_bytes(encode(json.loads(path.read_bytes())))
