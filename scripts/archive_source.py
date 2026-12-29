"""Archive the reproducible build inputs, including patches and vendor notices."""
import gzip
import hashlib
from pathlib import Path
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
ENTRIES = (".gitignore", "Cargo.lock", "Cargo.toml", "LICENSE", "README.md", "crates", "docs",
           "native", "resources", "scripts", "vendor")


def inputs(root):
    for name in ENTRIES:
        path = root / name
        if path.is_symlink() or not path.exists():
            raise ValueError(f"Invalid source root {name}")
        for item in sorted(path.rglob("*")) if path.is_dir() else [path]:
            if item.is_symlink():
                raise ValueError(f"Unexpected symlink {item}")
            if "__pycache__" in item.parts or item.name == ".DS_Store" or item.suffix == ".pyc":
                continue
            if item.is_file():
                yield item


def archive(root, destination):
    destination.mkdir(exist_ok=True, parents=True)
    files = list(inputs(root))
    with tempfile.TemporaryDirectory(dir=destination) as directory:
        output = Path(directory) / "source.tar.gz"
        with output.open("xb") as raw, gzip.GzipFile(filename="", mode="wb",
                 fileobj=raw, mtime=0) as gz, tarfile.open(fileobj=gz, mode="w|") as bundle:
            for path in files:
                entry = tarfile.TarInfo("RustWorkbench/" + path.relative_to(root).as_posix())
                entry.mode = 0o755 if path.stat().st_mode & 0o111 else 0o644
                entry.size = path.stat().st_size
                with path.open("rb") as data:
                    bundle.addfile(entry, data)
        with tarfile.open(output, "r:gz") as bundle:
            for member, path in zip(bundle, files, strict=True):
                if (member.name != "RustWorkbench/" + path.relative_to(root).as_posix()
                        or not member.isfile()
                        or bundle.extractfile(member).read() != path.read_bytes()):
                    raise ValueError(f"Archive verification failed for {path}")
        digest = hashlib.sha256(output.read_bytes()).hexdigest()
        final = destination / f"BASIC-R-source-{digest[:12]}.tar.gz"
        if final.exists():
            if final.is_symlink() or final.read_bytes() != output.read_bytes():
                raise FileExistsError(final)
        else:
            final.hardlink_to(output)
        print(f"{len(files)} files verified\n{digest}  {final}")


if __name__ == "__main__":
    archive(ROOT, ROOT / "dist")
