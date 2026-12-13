"""Explicit download only. Nothing is executed during staging."""

import argparse
from pathlib import Path
from shutil import copyfileobj
from tempfile import TemporaryDirectory
from urllib.request import urlopen

from checkpoint import REVISION, SHA256, verify_model


def fetch(destination):
    if destination.exists():
        verify_model(destination)
        return
    destination.parent.mkdir(parents=True, exist_ok=True)
    base = f"https://huggingface.co/Aneurologic/afm-juri-lite-32m/resolve/{REVISION}"
    with TemporaryDirectory(dir=destination.parent) as tmp:
        folder = Path(tmp) / "model"
        folder.mkdir()
        for name in SHA256:
            with (
                urlopen(f"{base}/{name}", timeout=120) as source,
                (folder / name).open("xb") as out,
            ):
                copyfileobj(source, out)
        verify_model(folder)
        folder.rename(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    fetch(parser.parse_args().destination)
