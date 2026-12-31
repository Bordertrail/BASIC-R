"""Exercise the bundled Sparkle updater in an isolated, non-interactive test host."""
import base64
from contextlib import ExitStack
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
import threading

from bundle import update_settings
from update_fixture import temporary_host


class Appcast(BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?", 1)[0]
        self.server.observed.append(path)
        if path not in ("/stable.xml", "/tip.xml"):
            self.send_error(404)
            return
        request = len(self.server.observed)
        if request == 4:
            self.send_error(404)
            return
        version = "1" if request == 6 else ("2.2" if path == "/tip.xml" else "2.1")
        xml = f"""<?xml version="1.0" encoding="utf-8"?>
        <rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
          <channel><title>UpdateTest</title><item><title>UpdateTest {version}</title>
            <sparkle:version>{version}</sparkle:version>
            <sparkle:shortVersionString>{version}</sparkle:shortVersionString>
            <enclosure url="http://127.0.0.1:{self.server.server_port}/never-download.zip"
                type="application/octet-stream" length="4096"/>
          </item></channel>
        </rss>""".encode()
        if request == 5:
            xml = b"<rss><channel><invalid"
        self.send_response(200)
        self.send_header("Content-Type", "application/rss+xml")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(xml)))
        self.end_headers()
        self.wfile.write(xml)


def run_host(exe, case, home):
    env = dict(HOME=str(home), CFFIXED_USER_HOME=str(home), PATH="/usr/bin:/bin")
    subprocess.run([exe, case], timeout=30, check=True, env=env)

root = Path(__file__).resolve().parents[1]
app = Path(os.environ.get("WB_BUNDLE", root/"dist/release/BASIC-R.app"))
framework = app/"Contents/Frameworks/Sparkle.framework"
subprocess.run(["codesign", "--verify", "--deep", "--strict", framework], check=True)
with tempfile.TemporaryDirectory(prefix="update-host-") as tmp, ExitStack() as hosts:
    base = Path(tmp)
    binary = base/"driver"
    subprocess.run(["xcrun", "clang", "-fobjc-arc", "-Wall", "-Werror", "-framework", "AppKit",
                    "-I", root/"vendor/sparkle/include", root/"scripts/test_updates.m",
                    "-o", binary], check=True)
    settings = {"WB_UPDATE_FEED": "https://stable.invalid/appcast.xml",
                "WB_UPDATE_TIP_FEED": "https://tip.invalid/appcast.xml",
                "WB_UPDATE_PUBLIC_KEY": base64.b64encode(os.urandom(32)).decode()}
    cases = ("loopback",) if sys.argv[1:] == ["--loopback"] else ("old", "fresh", "stable", "absent")
    for case in cases:
        home = base/case
        contents = home/"UpdateTest.app/Contents"
        (contents/"MacOS").mkdir(parents=True)
        (contents/"Frameworks").mkdir()
        subprocess.run(["ditto", framework, contents/"Frameworks/Sparkle.framework"], check=True)
        exe = contents/"MacOS/UpdateTest"
        subprocess.run(["ditto", binary, exe], check=True)
        if case == "stable":
            settings.pop("WB_UPDATE_TIP_FEED")
        if case == "absent":
            settings.clear()
        info = dict(CFBundleIdentifier=hosts.enter_context(temporary_host()),
                    CFBundleName="UpdateTest", CFBundleExecutable=exe.name,
                    CFBundleVersion="1", CFBundleShortVersionString="1", CFBundlePackageType="APPL",
                    LSBackgroundOnly=True, **update_settings(settings))
        def sign():
            (contents/"Info.plist").write_bytes(plistlib.dumps(info))
            subprocess.run(["codesign", "-s", "-", contents.parent], check=True)
        if case == "loopback":
            with HTTPServer(("127.0.0.1", 0), Appcast) as server:
                server.observed = []
                # Only the disposable driver uses HTTP. The shipping app
                # continues to require an independent HTTPS feed.
                url = f"http://127.0.0.1:{server.server_port}"
                info.update(SUFeedURL=url+"/stable.xml", WBTipFeedURL=url+"/tip.xml")
                sign()
                thread = threading.Thread(target=server.serve_forever, daemon=True)
                thread.start()
                try:
                    run_host(exe, case, home)
                finally:
                    server.shutdown()
                    thread.join()
                assert server.observed == ["/stable.xml", "/tip.xml"] * 3 + ["/stable.xml"], server.observed
                print("Sparkle feed requests verified, no payload requested")
        else:
            sign()
            run_host(exe, case, home)
print("Sparkle checks passed", cases)
