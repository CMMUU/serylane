"""Compile inert subprocesses. Never launch the actual app, core or services."""
from pathlib import Path
import subprocess
import tempfile
from install import idle, OS, require

require(OS == "macos")
source = b"""#include <unistd.h>
int main(void) {
    char ch;
    write(1,"x",1);
    read(0,&ch,1);
    return 0;
}
"""
with tempfile.TemporaryDirectory() as temp:
    for name, stable in [("serylane-gpui-preview", False), ("serylane", True),
                         ("mihomo-tun-helper", True)]:
        binary = Path(temp) / name
        subprocess.run(["cc", "-x", "c", "-", "-o", binary], input=source, check=True)
        with subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
            require(child.stdout.read(1) == b"x")
            try:
                idle(stable)
            except ValueError:
                print(name, "busy OK")
            else:
                raise AssertionError("busy executable missed")
