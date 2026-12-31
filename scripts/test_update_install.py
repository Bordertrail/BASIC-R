"""Test the real Sparkle download, replacement and relaunch in a disposable app."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import threading
import time

from bundle import update_settings
from update_fixture import temporary_host

ROOT = Path(__file__).resolve().parents[1]
APP = Path(os.environ.get("WB_BUNDLE", ROOT / "dist/release/BASIC-R.app"))
FRAMEWORK = APP / "Contents/Frameworks/Sparkle.framework"


class LocalUpdate(BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?", 1)[0]
        self.server.received.append(path)
        if path == "/stable.xml":
            data, mime = self.server.feed, "application/rss+xml"
        elif path == "/update.zip":
            data, mime = self.server.payload, "application/zip"
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        for start in range(0, len(data), 65536):
            try:
                self.wfile.write(data[start:start+65536])
            except (BrokenPipeError, ConnectionResetError):
                if path != "/update.zip" or len(self.server.received) != 2:
                    raise
                self.server.cancelled_at = start
                return
            if path == "/update.zip":
                time.sleep(.02)


def package(folder, binary, settings, version):
    app = folder / "UpdateTest.app"
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Frameworks").mkdir()
    subprocess.run(["ditto", binary, contents / "MacOS/UpdateTest"], check=True)
    subprocess.run(["ditto", FRAMEWORK, contents / "Frameworks/Sparkle.framework"], check=True)
    info = dict(settings, CFBundleVersion=version, CFBundleShortVersionString=version)
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    subprocess.run(["codesign", "-s", "-", app], check=True)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    return app


def check(folder, server, identifier):
    (folder / "owner").write_text(identifier)
    exe = folder / "driver"
    subprocess.run(["xcrun", "clang", "-fobjc-arc", "-Wall", "-Werror", "-framework", "AppKit",
                    "-I", ROOT / "vendor/sparkle/include", ROOT / "scripts/test_update_install.m",
                    "-o", exe], check=True)
    # Generate and hold the temporary key in memory. Only its public key and
    # the archive signature are returned. No keychain or credential files.
    signer = folder / "sign.swift"
    signer.write_text("""
import Foundation
import CryptoKit
let key = Curve25519.Signing.PrivateKey()
print(key.publicKey.rawRepresentation.base64EncodedString())
fflush(stdout)
guard readLine() == "sign" else { exit(1) }
let bytes = try Data(contentsOf: URL(fileURLWithPath: "update.zip"))
print(try key.signature(for: bytes).base64EncodedString())
""")
    base = f"http://127.0.0.1:{server.server_port}"
    with subprocess.Popen(["xcrun", "swift", signer], cwd=folder, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True) as key:
        public = key.stdout.readline().strip()
        settings = update_settings({"WB_UPDATE_FEED":"https://stable.invalid/stable.xml",
                                    "WB_UPDATE_PUBLIC_KEY":public})
        settings.update(CFBundleIdentifier=identifier, CFBundleName="UpdateTest",
                        CFBundleExecutable="UpdateTest", CFBundlePackageType="APPL",
                        LSUIElement=True, SUFeedURL=base+"/stable.xml")
        app = package(folder, exe, settings, "1")
        update = package(folder / "new", exe, settings, "2")
        archive = folder / "update.zip"
        subprocess.run(["ditto", "-c", "-k", "--keepParent", update, archive], check=True)
        signature = key.communicate("sign\n", timeout=10)[0].strip()
        if key.returncode or not signature:
            raise RuntimeError("Temporary signing failed")
    server.received = []
    server.cancelled_at = None
    server.payload = archive.read_bytes()
    server.feed = f"""<?xml version="1.0" encoding="utf-8"?>
    <rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
      <channel><title>UpdateTest</title><item><title>UpdateTest 2</title>
        <sparkle:version>2</sparkle:version>
        <sparkle:shortVersionString>2</sparkle:shortVersionString>
        <enclosure url="{base}/update.zip" length="{len(server.payload)}"
            type="application/octet-stream" sparkle:edSignature="{signature}"/>
      </item></channel>
    </rss>""".encode()
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        env = dict(HOME=str(folder), CFFIXED_USER_HOME=str(folder), PATH="/usr/bin:/bin")
        result = subprocess.run([app / "Contents/MacOS/UpdateTest"], cwd=folder, env=env,
                                timeout=45, stderr=subprocess.PIPE, text=True)
        print(result.stderr, flush=True)
        result.check_returncode()
        receipt = folder / "relaunched"
        for _ in range(150):
            if receipt.exists():
                break
            time.sleep(.1)
        assert "Signed update ready" in result.stderr and "phase=7 " in result.stderr
        assert "Cancelled download ended, retrying from version 1" in result.stderr
        assert server.received == ["/stable.xml", "/update.zip"] * 2, server.received
        assert server.cancelled_at and server.cancelled_at < len(server.payload)
        print("First download interrupted after", server.cancelled_at, "of", len(server.payload), "bytes")
        assert receipt.read_text() == identifier
        assert (app / "Contents/Info.plist").read_bytes() == (update / "Contents/Info.plist").read_bytes()
        assert (app / "Contents/MacOS/UpdateTest").read_bytes() == (update / "Contents/MacOS/UpdateTest").read_bytes()
        subprocess.run(["codesign","--verify","--deep","--strict",app], check=True)
        print("Sparkle isolated upgrade 1 -> 2, download, extraction, replacement, signature and relaunch passed")
    finally:
        server.shutdown()
        thread.join()


if __name__ == "__main__":
    subprocess.run(["codesign", "--verify", "--deep", "--strict", FRAMEWORK], check=True)
    with tempfile.TemporaryDirectory(prefix="wb-upgrade-") as temp, HTTPServer(("127.0.0.1", 0), LocalUpdate) as http:
        with temporary_host(install=True) as identifier:
            check(Path(temp), http, identifier)
