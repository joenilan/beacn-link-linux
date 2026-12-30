"""Let Orca discover the optional LinX app script after its built-in scripts."""

from pathlib import Path

from orca.scripts import apps

linx_scripts = str(Path(__file__).resolve().parent / "linx-apps")
if linx_scripts not in apps.__path__:
    apps.__path__.append(linx_scripts)
