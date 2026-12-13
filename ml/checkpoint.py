"""The reviewed, pinned CPU checkpoint. Reject unknown model code before importing."""

from hashlib import sha256
import json
from pathlib import Path
import os
import types

REVISION = "868f6abff569cb5d044de07be9296b9c1b4ddfac"
SHA256 = json.loads(Path(__file__).with_name("checkpoint.json").read_text())


def verify_model(path):
    root = Path(path)
    for name, expected in SHA256.items():
        file = root / name
        if file.is_symlink() or not file.is_file():
            raise ValueError(f"Missing or linked checkpoint asset: {name}")
        h = sha256()
        with file.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                h.update(chunk)
        if h.hexdigest() != expected:
            raise ValueError(f"Checkpoint checksum mismatch: {name}")
    return dict(SHA256)


def load_model(path):
    root = Path(path).resolve(strict=True)
    verify_model(root)
    os.environ["HF_HUB_OFFLINE"] = "1"
    # Avoid sys.path changes and unverified cached bytecode for the upstream loader.
    source = (root / "juri.py").read_bytes()
    if sha256(source).hexdigest() != SHA256["juri.py"]:
        raise ValueError("Juri loader changed")
    module = types.ModuleType("pinned_juri")
    exec(compile(source, "pinned_juri.py", "exec"), module.__dict__)
    return module.Juri.load(str(root), device="cpu")
