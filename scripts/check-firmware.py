#!/usr/bin/env python3
"""Compare a Tone Master Pro firmware image with what bintmp was written for.

    scripts/check-firmware.py path/to/ToneMasterPro_x.y.z.img

Needs unsquashfs (`brew install squashfs`). Reads the image and changes nothing. Exits
with 1 when something differs.

It cannot see the rules that are compiled into the unit's programs: the block count
limits, the cost of an unlisted block, and how the unit behaves.
"""

import json
import pathlib
import re
import subprocess
import sys
import tarfile
import tempfile

DATA = pathlib.Path(__file__).parent.parent / "crates" / "bintmp-core" / "data"

VERSION = "./fender/current/release-version"
SERVER = "./home/root/tm-stomp-server"
PROFILE = "./home/root/tm-stomp-product-profile/product_profile.json"

# Offered by the unit without being in its product profile.
UNPROFILED = {"ACD_UserIRTMS", "ACD_FxLoop1", "ACD_FxLoop2"}
CABINET_CATEGORIES = {"combos", "halfstacks", "bassAmps", "cabinets"}

# Every field message.rs writes or reads: number, name and type.
MESSAGES = {
    "FenderMessageTMS": "2 presetMessage PresetMessage, 3 settingsMessage SettingsMessage, "
    "4 connectionMessage ConnectionMessage, 10 batchStatus int32, "
    "13 userIRMessage UserIRMessage",
    "ConnectionMessage": "1 connectionRequest ConnectionRequest, "
    "2 connectionResponse ConnectionResponse, 3 connectionError ConnectionError, "
    "4 connectionHeartbeat ConnectionHeartbeat",
    "ConnectionRequest": "1 dummy bool",
    "ConnectionError": "1 errorEnum int32",
    "ConnectionHeartbeat": "1 dummy bool",
    "SettingsMessage": "1 currentFwRequest CurrentFwRequest, "
    "2 currentFwResponse CurrentFwResponse, 12 tapTempoBpm TapTempoBpm, "
    "47 footswitchSettingsRequest EmptyRequestMessage, "
    "48 footswitchSettingsResponse FootswitchSettings, "
    "66 currentBPMRequest CurrentBPMRequest",
    "CurrentFwRequest": "1 dummy bool",
    "CurrentFwResponse": "1 data string",
    "TapTempoBpm": "1 value float, 2 originatorId uint32",
    "EmptyRequestMessage": "1 dummy bool",
    "FootswitchSettings": "12 sceneChangeBehavior SceneChangeBehavior",
    "CurrentBPMRequest": "1 dummy bool",
    "UserIRMessage": "2 userIRListRequest UserIRListRequest",
    "UserIRListRequest": "1 dummy bool",
    "PresetMessage": "1 currentPresetInfoRequest CurrentPresetInfoRequest, "
    "2 currentPresetDataRequest CurrentPresetDataRequest, "
    "3 currentPresetDataChanged CurrentPresetDataChanged, "
    "4 presetListRequest PresetListRequest, 5 presetListResponse PresetListResponse, "
    "6 favoriteListRequest FavoriteListRequest, 8 presetDataRequest PresetDataRequest, "
    "9 presetDataChanged PresetDataChanged, 10 loadPreset LoadPreset, "
    "11 presetLoaded PresetLoaded, 12 changeParameter ChangeParameter, "
    "13 renameCurrentPreset RenameCurrentPreset, 14 saveCurrentPreset SaveCurrentPreset, "
    "15 clearUserPreset ClearUserPreset, "
    "22 currentPresetInfoChanged CurrentPresetInfoChanged, 25 presetChanged PresetChanged, "
    "33 nodeInserted NodeInserted, 34 insertNode InsertNode, 35 removeNode RemoveNode, "
    "36 nodeRemoved NodeRemoved, 39 replaceNode ReplaceNode, 40 nodeReplaced NodeReplaced, "
    "41 productProfileRequest ProductProfileRequest, 53 presetError PresetErrorMessage, "
    "76 setPresetLevel SetPresetLevel, 101 loadScene LoadScene, "
    "102 sceneLoaded SceneLoaded, 103 createScene CreateScene, "
    "104 sceneCreated SceneCreated, 107 setNodeSceneEdit SetNodeSceneEdit, "
    "108 nodeSceneEditSet NodeSceneEditSet, 117 importPresetRequest ImportPresetRequest",
    "CurrentPresetInfoRequest": "1 dummy bool",
    "CurrentPresetDataRequest": "1 dummy bool",
    "CurrentPresetDataChanged": "1 presetJson bytes",
    "PresetListRequest": "1 listEnum uint32",
    "PresetListResponse": "1 listEnum uint32, 2 record PresetListRecord",
    "PresetListRecord": "1 displayName string",
    "FavoriteListRequest": "1 dummy bool",
    "PresetDataRequest": "1 listEnum uint32, 2 presetSlot uint32",
    "PresetDataChanged": "2 presetSlot uint32, 3 presetJson string",
    "LoadPreset": "1 tabEnum uint32, 6 presetSlot uint32",
    "PresetLoaded": "1 tabEnum uint32, 6 presetSlot uint32",
    "ChangeParameter": "1 groupId string, 2 nodeId string, 3 parameterId string, "
    "5 floatVal float, 6 stringVal string, 7 boolVal bool",
    "RenameCurrentPreset": "1 displayName string",
    "SaveCurrentPreset": "1 userSlot uint32",
    "ClearUserPreset": "1 userSlot uint32",
    "CurrentPresetInfoChanged": "1 displayName string, 2 isDirty bool",
    "InsertNode": "1 groupId string, 2 nodeIdInsertLocation string, 3 fenderId string",
    "RemoveNode": "1 destGroup string, 2 nodeToRemove string",
    "ReplaceNode": "1 destGroup string, 2 nodeIdToReplace string, 3 fenderId string",
    "ProductProfileRequest": "1 request bool",
    "PresetErrorMessage": "1 error uint32",
    "SetPresetLevel": "1 presetLevel float",
    "LoadScene": "1 sceneSlot uint32",
    "SceneLoaded": "1 sceneSlot uint32",
    "CreateScene": "1 sceneName string",
    "SetNodeSceneEdit": "1 nodeId string, 2 groupId string, 3 sceneEditEnable bool",
    "ImportPresetRequest": "1 presetJson bytes",
}

# FieldDescriptorProto.Type
TYPES = {
    1: "double", 2: "float", 3: "int64", 4: "uint64", 5: "int32", 8: "bool",
    9: "string", 12: "bytes", 13: "uint32", 17: "sint32",
}  # fmt: skip


def read_image(image):
    """The unit's own files, by path. Nothing from its root filesystem is written out."""
    wanted = {VERSION, SERVER, PROFILE}
    found = {}
    with tempfile.TemporaryDirectory() as scratch:
        bundle = pathlib.Path(scratch) / "bundle"
        subprocess.run(
            ["unsquashfs", "-quiet", "-no-progress", "-dest", bundle, image], check=True
        )
        (root,) = bundle.glob("*.tar.gz")
        with tarfile.open(root, "r|gz") as files:
            for entry in files:
                if entry.name in wanted and entry.isfile():
                    found[entry.name] = files.extractfile(entry).read()
    missing = wanted - found.keys()
    if missing:
        sys.exit(f"The image has no {', '.join(sorted(missing))}. Its layout has changed.")
    return found


def varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if byte < 0x80:
            return value, at


def fields(data):
    """The fields of one protobuf message. Descriptors only use these two wire types."""
    at = 0
    while at < len(data):
        key, at = varint(data, at)
        value, at = varint(data, at)
        if key & 7 == 2:
            length = value
            value = data[at : at + length]
            at += length
        elif key & 7 != 0:
            raise ValueError("not a descriptor")
        yield key >> 3, value


def collect(message, into):
    parts = list(fields(message))
    name = next(value for field, value in parts if field == 1).decode()
    declared = {}
    for field, value in parts:
        if field == 2:
            described = dict(fields(value))
            if 6 in described:
                kind = described[6].decode().rsplit(".", 1)[-1]
            else:
                kind = TYPES.get(described[5], str(described[5]))
            declared[described[3]] = f"{described[1].decode()} {kind}"
        elif field == 3:
            collect(value, into)
    into.setdefault(name, declared)


def messages(server):
    """Every message the server's embedded descriptors declare."""
    found = {}
    for match in re.finditer(rb"\x0a([\x07-\x7f])[\w/]+\.proto", server):
        # A descriptor has no length of its own: it ends where its fields stop making sense.
        at = match.start()
        try:
            while True:
                key, value_at = varint(server, at)
                field, wire = key >> 3, key & 7
                if not 1 <= field <= 12 or wire not in (0, 2):
                    break
                if field == 1 and at != match.start():
                    break
                value, end = varint(server, value_at)
                if wire == 2:
                    body = server[end : end + value]
                    end += value
                    if field == 4:
                        collect(body, found)
                at = end
        except (IndexError, KeyError, StopIteration, UnicodeDecodeError, ValueError, TypeError):
            continue
    return found


def costs(server):
    start = server.index(b'{"productId": "tmStomp"')
    table = json.loads(server[start : server.index(b"\0", start)])
    modules = table["modules"]
    return table["utilizationBudget"], {
        m["fenderId"]: m["utilizationPercentage"] for m in modules
    }


def compare(server, profile):
    limits = json.loads((DATA / "limits.json").read_text())
    models = json.loads((DATA / "models.json").read_text())

    budget, cost = costs(server)
    if budget != limits["budget"]:
        yield f"budget: {limits['budget']} is now {budget}"
    for model in sorted(cost.keys() | limits["cost"].keys()):
        ours, theirs = limits["cost"].get(model), cost.get(model)
        if ours != theirs:
            yield f"cost of {model}: {ours} is now {theirs}"

    declared = messages(server)
    for name, expected in MESSAGES.items():
        if name not in declared:
            yield f"message {name}: not found"
            continue
        for row in expected.split(", "):
            number, field = row.split(" ", 1)
            theirs = declared[name].get(int(number))
            if theirs != field:
                yield f"message {name} field {number}: {field} is now {theirs}"

    offered, cabinets = set(), set()
    for category in profile["effectCategories"]:
        ids = {unit["FenderId"] for unit in category["dspUnits"]}
        offered |= ids
        if category["categoryName"] in CABINET_CATEGORIES:
            cabinets |= ids

    known = {m["id"] for m in models}
    for model in sorted(offered - known - limits["cost"].keys()):
        yield f"{model}: new block"
    for model in sorted(m["id"] for m in models if m["available"]):
        # The catalog lists an amp with its cabinet under the CabIR id.
        if not {model, model.removesuffix("CabIR")} & (offered | UNPROFILED):
            yield f"{model}: no longer offered"
    counted = set(limits["cabinet"]) | set(limits["cabinetExempt"])
    for model in sorted(cabinets - counted):
        yield f"{model}: has a cabinet and is not counted as one"

    present = set(re.findall(r"ACD_\w+", server.decode("latin-1")))
    listed = {limits["looper"], limits["fxLoopStereo"]}
    for name in ("convolution", "cabinet", "cabinetExempt", "fxLoops", "fxLoopMono", "cabCarryOver"):
        listed |= set(limits[name])
    for model in sorted(listed - present):
        yield f"{model}: in limits.json and not in the image"


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    files = read_image(sys.argv[1])
    version = files[VERSION].decode().strip()
    differences = list(compare(files[SERVER], json.loads(files[PROFILE])))
    for difference in differences:
        print(difference)
    if differences:
        sys.exit(f"{version}: {len(differences)} differences")

    known = json.loads((DATA / "limits.json").read_text())["firmware"]
    print(f"{version}: costs, messages and blocks match")
    if version not in known:
        print(f'Add "{version}" to the end of "firmware" in {DATA / "limits.json"}')


if __name__ == "__main__":
    main()
