#!/usr/bin/env python3
"""Rebuild crates/bintmp-core/data from a checkout of pcavadas/tmp-companion.

    scripts/import-catalog.py path/to/tmp-companion
"""

import json
import pathlib
import sys

models = pathlib.Path(sys.argv[1]) / "src" / "models"
data = pathlib.Path(__file__).parent.parent / "crates" / "bintmp-core" / "data"

guide = json.loads((models / "tmp-model-guide.json").read_text())
cpu = json.loads((models / "model-cpu.json").read_text())
sets = json.loads((models / "block-classification.json").read_text())
costs = cpu["cpuByBid"]

rows = {}
for block in guide["blocks"]:
    model = block["block_id"]
    if not model:
        continue
    # The guide lists an amp once per form under the head's id. The unit's own id for
    # the form with a cabinet carries a CabIR suffix.
    with_cab = f"{model}CabIR"
    if block["form"] in ("combo", "half_stack") and with_cab in costs:
        model = with_cab
    rows.setdefault(
        model,
        {
            "id": model,
            "name": block["block_name"],
            "models": block["real_unit"],
            "category": block["category"],
            "type": block["effect_type"],
            "available": block["available"],
        },
    )

limits = {
    "firmware": [cpu["firmware"]],
    "budget": cpu["budget"],
    "unknownCost": cpu["unknownCost"],
    "cost": costs,
    "convolution": sets["convolutionSet"],
    "cabinet": sets["cabinetSet"],
    "cabinetExempt": sets["cabinetExempt"],
    "looper": sets["glooper"],
    "fxLoops": sets["fxLoops"],
    "fxLoopStereo": sets["fxLoopStereo"],
    "fxLoopMono": sets["fxLoopMono"],
    "cabCarryOver": sets["cabsimCarryOver"],
}


def write(name, value):
    text = json.dumps(value, indent=1, ensure_ascii=False)
    (data / name).write_text(text + "\n")


write("models.json", list(rows.values()))
write("limits.json", limits)
print(f"{len(rows)} models, {len(costs)} costs")
