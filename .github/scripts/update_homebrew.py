"""Update only the version and architecture checksums in the amtop tap."""
import hashlib
import re
import sys
from pathlib import Path


def version(value):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", value):
        raise ValueError(f"Invalid version: {value}")
    return tuple(map(int, value.split(".")))


def update(tag, assets, formula):
    target = tag.removeprefix("v")
    original = formula.read_text()
    current, = re.findall(r'^  version "([^"]+)"$', original, re.M)
    if version(target) < version(current):
        print(f"Keeping newer tap version {current}")
        return

    updated = original.replace(f'  version "{current}"', f'  version "{target}"')
    sums = (assets / "SHA256SUMS").read_text().splitlines()
    for block, arch in [("arm", "aarch64"), ("intel", "x86_64")]:
        name = f"amtop-{tag}-macos-{arch}.tar.gz"
        digest = hashlib.sha256((assets / name).read_bytes()).hexdigest()
        if sums.count(f"{digest}  {name}") != 1:
            raise ValueError(f"Checksum mismatch for {name}")
        url = ('https://github.com/Yunie9/amtop/releases/download/v#{version}/'
               'amtop-v#{version}-macos-' + arch + '.tar.gz')
        prefix = f'  on_{block} do\n    url "{url}"\n    sha256 "'
        updated, count = re.subn(re.escape(prefix) + r'[0-9a-f]{64}"',
                                 prefix + digest + '"', updated)
        if count != 1:
            raise ValueError(f"Unexpected formula layout for {arch}")

    if updated == original:
        print(f"Tap already matches {tag}")
    elif version(target) == version(current):
        raise ValueError(f"Refusing to change checksums for published {tag}")
    else:
        formula.write_text(updated)


if __name__ == "__main__":
    update(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
