#!/usr/bin/env python3
"""easy-horizon: helpers for Java-free `horizon-server` setup.

- `fetch-minecraft`: download the pinned Minecraft version's client jar, server jar and
  libraries from Mojang into an official-launcher layout, checking every sha1.
- `update-manifest`: add a built `horizon-facts-<version>.zip` to `server-facts.json`.

Used by `.github/workflows/easy-facts.yml` to publish facts tables for new Minecraft
versions automatically. Nothing of Mojang's is committed to the repository.
"""

import argparse
import hashlib
import json
import os
import sys
import tempfile
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

OBJECTS = "https://resources.download.minecraft.net"
VERSION_MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
CHUNK = 1 << 20


def sha1_file(path: Path) -> str:
    digest = hashlib.sha1()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(CHUNK), b""):
            digest.update(chunk)
    return digest.hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(CHUNK), b""):
            digest.update(chunk)
    return digest.hexdigest()


def fetch(url: str) -> bytes:
    with urllib.request.urlopen(url, timeout=120) as response:
        return response.read()


def download(url: str, path: Path, sha1: str, size: int | None) -> None:
    if (
        path.is_file()
        and (size is None or path.stat().st_size == size)
        and sha1_file(path) == sha1
    ):
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = path.with_name(f"{path.name}.part-{os.getpid()}")
    try:
        digest = hashlib.sha1()
        total = 0
        with urllib.request.urlopen(url, timeout=120) as response, temp.open("wb") as out:
            while chunk := response.read(CHUNK):
                total += len(chunk)
                if size is not None and total > size:
                    raise RuntimeError(f"{url}: larger than {size} bytes")
                digest.update(chunk)
                out.write(chunk)
        actual = digest.hexdigest()
        if actual != sha1:
            raise RuntimeError(f"{url}: checksum is {actual}, expected {sha1}")
        if size is not None and total != size:
            raise RuntimeError(f"{url}: {total} bytes, expected {size}")
        temp.replace(path)
    finally:
        temp.unlink(missing_ok=True)


def safe_relative(value: str) -> Path:
    if not value or value.startswith("/") or "\\" in value:
        raise ValueError(f"unsafe path in Mojang's file: {value!r}")
    parts = value.split("/")
    if any(part in ("", ".", "..") or ":" in part for part in parts):
        raise ValueError(f"unsafe path in Mojang's file: {value!r}")
    return Path(*parts)


def fetch_minecraft(args: argparse.Namespace) -> None:
    lock = json.loads(Path(args.lock).read_text())["minecraft"]
    version = lock["version"]
    manifest_sha1 = lock["manifest_sha1"]
    accepted_manifest = {manifest_sha1, *lock.get("accepted_manifest_sha1", [])}
    root = Path(args.minecraft_dir).resolve()
    versions = root / "versions" / version
    versions.mkdir(parents=True, exist_ok=True)

    manifest_path = versions / f"{version}.json"
    if not (manifest_path.is_file() and sha1_file(manifest_path) in accepted_manifest):
        pinned = f"https://piston-meta.mojang.com/v1/packages/{manifest_sha1}/{version}.json"
        try:
            body = fetch(pinned)
            if hashlib.sha1(body).hexdigest() not in accepted_manifest:
                raise RuntimeError(f"{pinned}: checksum is not the pinned version file")
        except Exception as pinned_error:
            listing = json.loads(fetch(VERSION_MANIFEST))
            entry = next(
                (v for v in listing.get("versions", []) if v.get("id") == version), None
            )
            if entry is None:
                raise RuntimeError(f"Minecraft {version} is not in Mojang's version list") from pinned_error
            body = fetch(entry["url"])
            if hashlib.sha1(body).hexdigest() not in accepted_manifest:
                raise RuntimeError(
                    f"Mojang lists a different {version} version file than research-lock.json pins"
                )
        manifest_path.write_bytes(body)

    manifest = json.loads(manifest_path.read_text())
    client = manifest["downloads"]["client"]
    server = manifest["downloads"]["server"]
    specs: list[tuple[str, Path, str, int | None]] = [
        (client["url"], versions / f"{version}.jar", lock["client_sha1"], client.get("size")),
        (
            server["url"],
            versions / f"{version}-server.jar",
            lock["server_sha1"],
            server.get("size"),
        ),
    ]
    for library in manifest.get("libraries", []):
        artifact = (library.get("downloads") or {}).get("artifact")
        if not artifact:
            continue
        specs.append(
            (
                artifact["url"],
                root / "libraries" / safe_relative(artifact["path"]),
                artifact["sha1"],
                artifact.get("size"),
            )
        )
    # The asset index is not needed to build the computed tables, but keep it for completeness.
    index = manifest.get("assetIndex")
    if index:
        specs.append(
            (
                index["url"],
                root / "assets/indexes" / safe_relative(f"{index['id']}.json"),
                index["sha1"],
                index.get("size"),
            )
        )

    print(f"Downloading {len(specs)} Minecraft {version} files into {root}...")
    with ThreadPoolExecutor(max_workers=8) as pool:
        futures = [pool.submit(download, url, path, sha1, size) for url, path, sha1, size in specs]
        for future in futures:
            future.result()
    print(f"Downloaded Minecraft {version} files.")


def update_manifest(args: argparse.Namespace) -> None:
    manifest_path = Path(args.manifest)
    if manifest_path.is_file():
        document = json.loads(manifest_path.read_text())
    else:
        document = {"schema": 1, "versions": {}}
    document.setdefault("schema", 1)
    versions = document.setdefault("versions", {})
    lock = json.loads(Path(args.lock).read_text())["minecraft"]
    archive = Path(args.zip)
    if not archive.is_file():
        raise RuntimeError(f"{archive} is not a file")
    versions[args.version] = {
        "url": args.url,
        "sha256": sha256_file(archive),
        "sha1": sha1_file(archive),
        "size": archive.stat().st_size,
        "manifest_sha1": lock["manifest_sha1"],
        "client_sha1": lock["client_sha1"],
        "output_version": args.output_version,
    }
    text = json.dumps(document, indent=2, sort_keys=True) + "\n"
    target = Path(args.output)
    target.parent.mkdir(parents=True, exist_ok=True)
    temp = target.with_name(f"{target.name}.tmp-{os.getpid()}")
    temp.write_text(text)
    temp.replace(target)


def main() -> int:
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="command", required=True)
    fetch_parser = sub.add_parser("fetch-minecraft")
    fetch_parser.add_argument("--minecraft-dir", required=True)
    fetch_parser.add_argument("--lock", default="research-lock.json")
    fetch_parser.set_defaults(func=fetch_minecraft)

    manifest_parser = sub.add_parser("update-manifest")
    manifest_parser.add_argument("--manifest", required=True)
    manifest_parser.add_argument("--version", required=True)
    manifest_parser.add_argument("--url", required=True)
    manifest_parser.add_argument("--zip", required=True)
    manifest_parser.add_argument("--output-version", required=True)
    manifest_parser.add_argument("--lock", default="research-lock.json")
    manifest_parser.add_argument("--output", required=True)
    manifest_parser.set_defaults(func=update_manifest)
    args = parser.parse_args()
    args.func(args)
    return 0


if __name__ == "__main__":
    sys.exit(main())
