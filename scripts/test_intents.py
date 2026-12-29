"""Validate exported actions without invoking Shortcuts or reading user workflows."""
import argparse
import json
from pathlib import Path
from intent_metadata import encode


def load(app):
    return json.loads((app / "Contents/Resources/Metadata.appintents/extract.actionsdata").read_bytes())


def signature(metadata):
    # Normalize dictionaries emitted as alternating pairs by Xcode. Preserve
    # the visible order of parameters and enum choices.
    metadata = json.loads(encode(metadata))
    actions = metadata["actions"]
    entities = metadata["entities"]
    queries = metadata["queries"]
    assert len(actions) == 12
    assert set(entities) == {"TerminalEntity", "CommandEntity"}
    assert set(queries) == {"TerminalQuery", "CommandQuery"}
    for kind, entity in entities.items():
        key = kind.removesuffix("Entity") + "Query"
        q = queries[key]
        assert q["defaultQueryForEntity"] and q["entityType"] == kind
        assert q["fullyQualifiedIdentifier"] == entity["defaultQueryIdentifier"]
        assert q["visibilityMetadata"]["isDiscoverable"]
        if "resultValueType" in q:
            assert q["resultValueType"]["entity"]["wrapper"]["typeName"] == kind
    palette = actions["CommandPaletteIntent"]
    assert palette["outputType"]["primitive"]["wrapper"]["typeIdentifier"] == 1
    params = palette["parameters"]
    assert [(p["name"], p["valueType"]["entity"]["wrapper"]["typeName"],
             p["dynamicOptionsSupport"], p["isOptional"]) for p in params] == [
        ("terminal", "TerminalEntity", 2, False), ("command", "CommandEntity", 1, False)]
    assert [p["identifier"] for p in entities["CommandEntity"]["properties"]] == [
        "title", "description", "action"]
    # Compare complete declarations, including property labels, discovery,
    # parameter summaries, query options and output flags. Only compiler-local
    # Swift names and separately reported SDK fields differ between the builds.
    enums = {e["identifier"]: e for e in metadata["enums"]}
    assert len(enums) == len(metadata["enums"])
    groups = dict(actions=actions, entities=entities, queries=queries, enums=enums)
    module = palette["fullyQualifiedTypeName"].split(".")[0]
    for group, items in groups.items():
        for name, item in items.items():
            field = "fullyQualifiedIdentifier" if group == "queries" else "fullyQualifiedTypeName"
            qualified = item.pop(field)
            assert qualified.startswith(module + ".") and qualified.endswith("." + name)
            item.pop("mangledTypeName", None)
            item.pop("mangledTypeNameV2", None)
    for entity in entities.values():
        # Already checked against this module's own query above.
        entity.pop("defaultQueryIdentifier")
    for action in actions.values():
        for parameter in action["parameters"]:
            if "resolvableInputTypes" in parameter:
                parameter["resolvableInputTypes"].sort(key=lambda t: json.dumps(t, sort_keys=True))
        action.pop("supportedModes", None)
    for query in queries.values():
        query.pop("resultValueType", None)
    for enum in enums.values():
        enum.pop("numericFormatTypeName", None)
    palette["availabilityAnnotations"]["LNPlatformNameMACOS"].pop("introducedVersion")
    return groups


def sdk_fields(metadata):
    palette = metadata["actions"]["CommandPaletteIntent"]
    mac = palette["availabilityAnnotations"]["LNPlatformNameMACOS"]
    result = {"CommandPaletteIntent minimum": mac["introducedVersion"]}
    for name, action in metadata["actions"].items():
        result[f"{name} supportedModes"] = action.get("supportedModes")
    for name, query in metadata["queries"].items():
        result[f"{name} resultValueType"] = query.get("resultValueType")
    for enum in metadata["enums"]:
        result[enum["identifier"] + " numericFormatTypeName"] = enum.get("numericFormatTypeName")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("app", type=Path)
    parser.add_argument("--reference", type=Path)
    args = parser.parse_args()
    actual = load(args.app)
    checked = signature(actual)
    if args.reference:
        ref = load(args.reference)
        original = signature(ref)
        for group in original:
            if checked[group].keys() != original[group].keys():
                raise ValueError(f"Shortcuts {group} identifiers differ")
            for name, data in original[group].items():
                if checked[group].get(name) != data:
                    raise ValueError(f"Shortcuts {group} mismatch in {name}")
        candidate_sdk = sdk_fields(actual)
        for field, value in sdk_fields(ref).items():
            if value != candidate_sdk[field]:
                print("SDK difference", field, value, "->", candidate_sdk[field])
                # Older tools omit entire fields. Never ignore two conflicting
                # values or a regression between builds with the same tools.
                known_minimum = (field == "CommandPaletteIntent minimum"
                                 and (value, candidate_sdk[field]) == ("14.2", "14.0"))
                if (ref["generator"] == actual["generator"]
                        or (not known_minimum and None not in (value, candidate_sdk[field]))):
                    raise ValueError(f"Shortcuts mismatch in {field}")
        for label, info in (("reference", ref), ("candidate", actual)):
            action = info["actions"]["CommandPaletteIntent"]
            mac = action["availabilityAnnotations"]["LNPlatformNameMACOS"]
            print(label, "minimum", mac["introducedVersion"], "modes", action.get("supportedModes"),
                  "resultValueType", "resultValueType" in info["queries"]["CommandQuery"])
    print("Verified 12 action signatures, two entities and two query bindings")
    if args.reference:
        print("Matched", sum(len(a["parameters"]) for a in actual["actions"].values()),
              "parameters and", len(checked["enums"]), "ordered enum lists")
