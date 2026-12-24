"""Export only the generated Rust test fixture to the isolated CI workspace."""
import os
from pathlib import Path
import shutil
import sys

if (os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted" or
        os.environ.get("GITHUB_REF") != "refs/heads/dev/preview-native-formats"):
    sys.exit(2)
root = Path(os.environ["QA_ROOT"]).resolve()
root.relative_to(Path(os.environ["RUNNER_TEMP"]).resolve())
shutil.copytree(Path(sys.argv[1]) / "com.cmmuu.mihomodesktop", root / "seed")
