"""Reduces a rigged unit model (.glb) to the small form the client draws.

    uv run --script tools/unit_models/reduce.py OUT_DIR TRIANGLES ATLAS_SIDE UNIT.glb...

Writes OUT_DIR/<name>.unitmodel (one mesh, its poses) and OUT_DIR/<name>.png (its colour atlas), and
OUT_DIR/provenance.ron, which says what they were made from. The models must lie in a git checkout.
README.md describes the format and what a model must bring. The same input gives the same bytes.
"""

# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.2.4", "pillow==11.1.0", "meshoptimizer==0.2.30a0"]
# ///

import ctypes
import hashlib
import io
import json
import struct
import subprocess
import sys
from pathlib import Path

import meshoptimizer
import numpy as np
from meshoptimizer.simplifier import lib
from PIL import Image

MAGIC = b"SSUM"
VERSION = 1
POSES_PER_SECOND = 48
CLIPS = ("Walk", "Attack")
# meshoptimizer's SimplifyPermissive: collapse across seams.
PERMISSIVE = 1 << 5
# The views a triangle must be seen in: the match camera's pitch, turns around the model, points
# drawn and pixels a side in each, and the least pixels of all views together.
VIEW_PITCH, VIEWS, VIEW_POINTS, VIEW_SIDE, SEEN_PIXELS = np.radians(55), 8, 600_000, 256, 6
# The package leaves this function's signature out, and ctypes then takes no float.
_POINTER, _SIZE = ctypes.c_void_p, ctypes.c_size_t
lib.meshopt_simplifyWithAttributes.argtypes = [
    *(_POINTER, _POINTER, _SIZE, _POINTER, _SIZE, _SIZE, _POINTER, _SIZE, _POINTER, _SIZE, _POINTER),
    *(_SIZE, ctypes.c_float, ctypes.c_uint, _POINTER),
]
lib.meshopt_simplifyWithAttributes.restype = _SIZE
COMPONENTS = {5121: np.uint8, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}
WIDTHS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


class Glb:
    """The parts of a binary glTF file this tool reads."""

    def __init__(self, path):
        data = Path(path).read_bytes()
        length = struct.unpack("<I", data[12:16])[0]
        self.json = json.loads(data[20 : 20 + length])
        self.blob = data[20 + length + 8 :]

    def view(self, index):
        view = self.json["bufferViews"][index]
        start = view.get("byteOffset", 0)
        return self.blob[start : start + view["byteLength"]]

    def array(self, index):
        """An accessor as (count, width), integers normalised where it says so."""
        accessor = self.json["accessors"][index]
        kind, width = COMPONENTS[accessor["componentType"]], WIDTHS[accessor["type"]]
        view = self.json["bufferViews"][accessor["bufferView"]]
        size = np.dtype(kind).itemsize * width
        if view.get("byteStride", size) != size:
            raise SystemExit("interleaved vertex data is not supported")
        raw = np.frombuffer(self.view(accessor["bufferView"]), kind, accessor["count"] * width, accessor.get("byteOffset", 0))
        out = raw.reshape(-1, width)
        return out / np.iinfo(kind).max if accessor.get("normalized") else out


def matrix(translation, rotation, scale):
    x, y, z, w = rotation / np.linalg.norm(rotation)
    out = np.eye(4)
    out[:3, :3] = np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
    ) * scale
    out[:3, 3] = translation
    return out


def sample(times, values, at, step, turns):
    """A channel's value at the time `at`, clamped to its ends."""
    after = int(np.searchsorted(times, at, side="right"))
    if after == 0 or after == len(times) or step:
        return values[max(after - 1, 0)]
    a, b = values[after - 1], values[after]
    share = (at - times[after - 1]) / (times[after] - times[after - 1])
    if turns and np.dot(a, b) < 0:
        b = -b
    return a + (b - a) * share


def poses(glb, clip):
    """The clip's joint matrices (poses, joints, 3, 4), one every 1 / POSES_PER_SECOND, and its length."""
    nodes, skin = glb.json["nodes"], glb.json["skins"][0]
    animation = next((a for a in glb.json["animations"] if a["name"] == clip), None)
    if animation is None:
        raise SystemExit(f"the model has no clip {clip}")
    channels, start, end = [], np.inf, 0.0
    for channel in animation["channels"]:
        sampler = animation["samplers"][channel["sampler"]]
        times = glb.array(sampler["input"])[:, 0].astype(float)
        start, end = min(start, times[0]), max(end, times[-1])
        step = sampler["interpolation"] == "STEP"
        channels.append((channel["target"], times, glb.array(sampler["output"]).astype(float), step))
    parents = {child: i for i, node in enumerate(nodes) for child in node.get("children", [])}
    inverse = glb.array(skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1).astype(float)
    count = max(int(round((end - start) * POSES_PER_SECOND)), 1)
    out = []
    # The last pose is the clip's end; a loop's end is its beginning.
    for index in range(count + 1):
        local = [
            [np.array(n.get("translation", [0, 0, 0.0])), np.array(n.get("rotation", [0, 0, 0, 1.0])), np.array(n.get("scale", [1, 1, 1.0]))]
            for n in nodes
        ]
        for target, times, values, step in channels:
            lane = ("translation", "rotation", "scale").index(target["path"])
            at = start + (end - start) * index / count
            local[target["node"]][lane] = sample(times, values, at, step, lane == 1)
        world = {}

        def placed(node):
            if node not in world:
                own = matrix(*local[node])
                world[node] = placed(parents[node]) @ own if node in parents else own
            return world[node]

        out.append([(placed(j) @ inverse[i])[:3] for i, j in enumerate(skin["joints"])])
    return np.array(out, np.float32), end - start


def merged(glb):
    """The model's primitives as one triangle list with the materials written into the vertices."""
    parts, faces, base = [], [], 0
    for mesh in glb.json["meshes"]:
        for primitive in mesh["primitives"]:
            lanes = primitive["attributes"]
            material = glb.json["materials"][primitive["material"]]
            surface = material["pbrMetallicRoughness"]
            texture = surface.get("baseColorTexture")
            count = len(glb.array(lanes["POSITION"]))
            uv = np.zeros((count, 2))
            if texture:
                uv = glb.array(lanes[f"TEXCOORD_{texture.get('texCoord', 0)}"])
            glow = max(material.get("emissiveFactor", [0.0]))
            glow *= material.get("extensions", {}).get("KHR_materials_emissive_strength", {}).get("emissiveStrength", 1.0)
            colour = surface.get("baseColorFactor", [1.0] * 4)[:3]
            paint = [*colour, 1.0 if texture else 0.0, surface.get("roughnessFactor", 1.0), glow / 8.0]
            parts.append(
                np.hstack(
                    [glb.array(lanes["POSITION"]), glb.array(lanes["NORMAL"]), uv, np.tile(paint, (count, 1)), glb.array(lanes["JOINTS_0"]), glb.array(lanes["WEIGHTS_0"])]
                )
            )
            faces.append(glb.array(primitive["indices"])[:, 0].astype(np.uint32) + base)
            base += count
    return np.vstack(parts).astype(np.float32), np.concatenate(faces)


def atlas(glb, side):
    sources = {
        glb.json["textures"][m["pbrMetallicRoughness"]["baseColorTexture"]["index"]]["source"]
        for m in glb.json["materials"]
        if "baseColorTexture" in m["pbrMetallicRoughness"]
    }
    if len(sources) != 1:
        raise SystemExit(f"the materials must share one colour atlas, not {len(sources)}")
    image = glb.json["images"][sources.pop()]
    return Image.open(io.BytesIO(glb.view(image["bufferView"]))).convert("RGB").resize((side, side), Image.LANCZOS)


def seen(vertices, faces, clips):
    """`faces` without the triangles the game's camera hardly ever sees.

    The models are put together from hundreds of closed parts that reach into each other, and the
    camera looks down at one angle, so much of them is never on screen. A cloud of points on the
    triangles is drawn from every side in several poses, and a triangle stays if enough pixels show it.
    """
    corners = faces.reshape(-1, 3)
    shown = np.zeros(len(corners), int)
    random = np.random.default_rng(20261225)
    for clip, _ in clips:
        for pose in clip[:: max(len(clip) // 4, 1)]:
            joints = pose[vertices[:, 14:18].astype(int)]
            moved = np.einsum("vjrc,vc,vj->vr", joints, np.hstack([vertices[:, :3], np.ones((len(vertices), 1))]), vertices[:, 18:22])
            points = moved[corners]
            area = np.linalg.norm(np.cross(points[:, 1] - points[:, 0], points[:, 2] - points[:, 0]), axis=1)
            picked = random.choice(len(corners), VIEW_POINTS, p=area / area.sum())
            a, b = random.random((2, VIEW_POINTS, 1))
            a, b = np.where(a + b > 1, 1 - a, a), np.where(a + b > 1, 1 - b, b)
            cloud = points[picked, 0] * (1 - a - b) + points[picked, 1] * a + points[picked, 2] * b
            size = np.ptp(cloud, axis=0).max() * 1.5
            for turn in np.arange(VIEWS) * 2 * np.pi / VIEWS:
                x = cloud[:, 0] * np.cos(turn) - cloud[:, 2] * np.sin(turn)
                z = cloud[:, 0] * np.sin(turn) + cloud[:, 2] * np.cos(turn)
                down = z * np.sin(VIEW_PITCH) - cloud[:, 1] * np.cos(VIEW_PITCH)
                near = cloud[:, 1] * np.sin(VIEW_PITCH) + z * np.cos(VIEW_PITCH)
                pixel = ((x / size + 0.5) * VIEW_SIDE).astype(int) * VIEW_SIDE * 2 + ((down / size + 0.5) * VIEW_SIDE).astype(int)
                order = np.lexsort((near, pixel))
                last = np.append(pixel[order][1:] != pixel[order][:-1], True)
                shown += np.bincount(picked[order[last]], minlength=len(corners))
    return corners[shown >= SEEN_PIXELS].ravel()


def simplified(vertices, faces, triangles):
    """`faces` brought down to about `triangles`, and the vertices they still use, in order of use."""
    unique, place = np.unique(vertices, axis=0, return_inverse=True)
    unique, faces = np.ascontiguousarray(unique), place.ravel()[faces].astype(np.uint32)
    weights = np.array([0.35] * 3 + [0.6] * 2 + [0.5] * 6, np.float32)
    kept = np.zeros(len(faces), np.uint32)
    count = meshoptimizer.simplify_with_attributes(
        kept, faces, np.ascontiguousarray(unique[:, :3]), np.ascontiguousarray(unique[:, 3:14]), weights,
        target_index_count=triangles * 3, target_error=1.0, options=PERMISSIVE,
    )
    used, first, faces = np.unique(kept[:count], return_index=True, return_inverse=True)
    order = np.argsort(first)
    rank = np.empty_like(order)
    rank[order] = np.arange(len(order))
    return unique[used[order]], rank[faces].astype(np.uint16)


def reduce(path, out, triangles, side):
    glb = Glb(path)
    vertices, faces = merged(glb)
    before = len(faces) // 3
    clips = [poses(glb, clip) for clip in CLIPS]
    faces = seen(vertices, faces, clips)
    in_view = len(faces) // 3
    vertices, faces = simplified(vertices, faces, triangles)
    joints = clips[0][0].shape[1]
    if joints > 255 or len(vertices) > 65535:
        raise SystemExit("too many joints or vertices")
    weights = vertices[:, 18:22] / vertices[:, 18:22].sum(1, keepdims=True)
    # The rounding error goes to the strongest joint, so the weights add up to 255.
    packed = np.floor(weights * 255 + 0.5).astype(int)
    packed[np.arange(len(packed)), packed.argmax(1)] += 255 - packed.sum(1)
    unit = lambda lanes: np.clip(np.round(lanes * 255), 0, 255).astype(np.uint8)
    normal = vertices[:, 3:6] / np.maximum(np.linalg.norm(vertices[:, 3:6], axis=1, keepdims=True), 1e-6)
    # Colours are stored as their square root, as their dark end needs the steps.
    paint = np.hstack([np.sqrt(np.clip(vertices[:, 8:11], 0, 1)), vertices[:, 11:12]])
    finish = np.hstack([vertices[:, 12:14], np.zeros((len(vertices), 2))])
    body = [
        MAGIC,
        struct.pack("<5I", VERSION, len(vertices), len(faces), joints, len(clips)),
        *(struct.pack("<If", len(p), seconds) for p, seconds in clips),
        vertices[:, :3].astype("<f4").tobytes(),
        normal.astype("<f4").tobytes(),
        vertices[:, 6:8].astype("<f4").tobytes(),
        unit(paint).tobytes(),
        unit(finish).tobytes(),
        vertices[:, 14:18].astype(np.uint8).tobytes(),
        packed.astype(np.uint8).tobytes(),
        faces.astype("<u2").tobytes(),
        *(p.astype("<f4").tobytes() for p, _ in clips),
    ]
    name = Path(path).stem
    (out / f"{name}.unitmodel").write_bytes(b"".join(body))
    atlas(glb, side).save(out / f"{name}.png", optimize=True)
    size = sum((out / f"{name}.{kind}").stat().st_size for kind in ("unitmodel", "png")) // 1024
    top = vertices[:, 1].max()
    print(f"{name}: {before} -> {in_view} seen -> {len(faces) // 3} triangles, {len(vertices)} vertices, {joints} joints, height {top:.2f}, {size} KiB")


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def provenance(paths, out, triangles, side):
    """Writes what the files in `out` were made from; the test that checks it names the fields."""
    git = lambda *words: subprocess.run(["git", "-C", Path(paths[0]).parent, *words], check=True, capture_output=True, text=True).stdout.strip()
    root = Path(git("rev-parse", "--show-toplevel"))
    if git("status", "--porcelain", "--", *(str(Path(path).resolve()) for path in paths)):
        raise SystemExit("the models differ from their repository's commit")
    rows = "".join(
        f'        "{Path(path).stem}": (source: "{Path(path).resolve().relative_to(root)}", source_sha256: "{digest(path)}",\n'
        f'            model_sha256: "{digest(out / f"{Path(path).stem}.unitmodel")}",\n'
        f'            atlas_sha256: "{digest(out / f"{Path(path).stem}.png")}"),\n'
        for path in paths
    )
    (out / "provenance.ron").write_text(
        "// Where the unit models come from; written by tools/unit_models/reduce.py.\n(\n"
        "    origin: \"The owner's own work, generated by the scripts of the repository below\",\n"
        f'    repository: "{git("remote", "get-url", "origin")}",\n    commit: "{git("rev-parse", "HEAD")}",\n'
        f"    triangles: {triangles},\n    atlas_side: {side},\n    models: {{\n{rows}    }},\n)\n"
    )


def main():
    if len(sys.argv) < 5:
        raise SystemExit(__doc__)
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    triangles, side = int(sys.argv[2]), int(sys.argv[3])
    for path in sys.argv[4:]:
        reduce(path, out, triangles, side)
    provenance(sys.argv[4:], out, triangles, side)


if __name__ == "__main__":
    main()
