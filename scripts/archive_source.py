"""Archive the reproducible build inputs, including patches and vendor notices."""
import argparse
import gzip
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

from cleanup import locked, prune_sources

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
        with locked(destination):
            if final.exists():
                if final.is_symlink() or final.read_bytes() != output.read_bytes():
                    raise FileExistsError(final)
                final.touch()
            else:
                final.hardlink_to(output)
            prune_sources(destination, True)
        print(f"{len(files)} files verified\n{digest}  {final}")
        return final


def verify_build(root):
    # Use a private copy of the verified Zig kit when available. Cargo
    # compiles from the extracted source in a completely separate target.
    target = root / "target"
    target.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="from-archive-", dir=target) as tmp:
        tmp = Path(tmp)
        source = archive(root, tmp)
        with tarfile.open(source) as data:
            data.extractall(tmp, filter="data")
        project = tmp / "RustWorkbench"
        cache = root / ".cache"
        if (cache / "ghostty/.workbench-built").is_file():
            shutil.copytree(cache / "ghostty", project / ".cache/ghostty",
                            symlinks=True, ignore=shutil.ignore_patterns(".zig-cache", "zig-pkg"))
        for spark in cache.glob("Sparkle-*.zip"):
            (project / ".cache").mkdir(exist_ok=True)
            shutil.copyfile(spark, project / ".cache" / spark.name)
        env = dict(os.environ, CARGO_TARGET_DIR=str(project / "target"))
        for key in ("CARGO_BUILD_BUILD_DIR", "WB_BUNDLE", "WB_ENGINE_PROBE"):
            env.pop(key, None)
        subprocess.run(["scripts/installer.sh"], cwd=project, env=env, check=True)
        print("Source archive build verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify-build", action="store_true")
    if parser.parse_args().verify_build:
        verify_build(ROOT)
    else:
        archive(ROOT, ROOT / "dist" / "sources")
