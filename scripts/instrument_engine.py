"""Build an isolated, instrumented Zig archive for WB_RUNTIME_GROUPS=engine only.

Requires a successful normal scripts/engine.sh build. Never edits the pinned
checkout, headers, library, installed app, or a release staging directory.
"""
from pathlib import Path
import os
import subprocess
import tempfile
import scratch

root=Path(__file__).resolve().parents[1]
def instrument(source,name,old,new):
    path=source/"src"/name
    data=path.read_text()
    if data.count(old)!=1:
        raise RuntimeError(f"Unexpected probe site in {name}")
    path.write_text(data.replace(old,new))

def build(out, lease):
    source=out/"ghostty"
    env=dict(os.environ,DEVELOPER_DIR=os.getenv("DEVELOPER_DIR","/Applications/Xcode-16.4.app/Contents/Developer"))
    inputs=Path(env.get("BASIC_R_BUILD_ROOT") or (root if (root/".cache/ghostty").is_dir() else out/"inputs"))
    env["BASIC_R_BUILD_ROOT"]=str(inputs)
    zig=inputs/".cache/tools/zig-aarch64-macos-0.17.1/zig"
    subprocess.run(["scripts/engine.sh"],cwd=root,env=env,check=True,pass_fds=(lease,))
    subprocess.run(["/bin/cp","-cR",inputs/".cache/ghostty",source],check=True,pass_fds=(lease,))
    instrument(source,"renderer/generic.zig",'log.info("created display link", .{});',
               'std.debug.print("QA display link created\\n", .{});')
    instrument(source,"renderer/generic.zig","if (!self.config.vsync) return;",
               'if (!self.config.vsync) { std.debug.print("QA display link skipped\\n", .{}); return; }')
    instrument(source,"terminal/PageList.zig","node.data = .{ .compressed = compressed };",
               'node.data = .{ .compressed = compressed };\n    std.debug.print("QA page compressed bytes={d}\\n", .{compressed.encoded.len});')
    instrument(source,"renderer/Thread.zig","if (!thread.config.scrollback_compression) return;",
               'if (!thread.config.scrollback_compression) { std.debug.print("QA compression disabled\\n", .{}); return; }')
    instrument(source,"apprt/embedded.zig","_ = CGSSetWindowBackgroundBlurRadius(",
               "const status = CGSSetWindowBackgroundBlurRadius(")
    instrument(source,"apprt/embedded.zig",'@intCast(config.@"background-blur".cval()),\n        );',
               '@intCast(config.@"background-blur".cval()),\n        );\n        std.debug.print("QA blur radius={d} status={d}\\n", .{config.@"background-blur".cval(),status});')
    build_env=dict(env,ZIG_LOCAL_CACHE_DIR=str(out/"zig-cache"),ZIG_GLOBAL_CACHE_DIR=str(out/"global-cache"))
    subprocess.run([zig,"build","-Demit-macos-app=false","-Demit-xcframework=true","-Dxcframework-target=native",
                    "-Doptimize=ReleaseFast"],env=build_env,cwd=source,check=True,pass_fds=(lease,))
    archive=source/"macos/GhosttyKit.xcframework/macos-arm64/libghostty-internal.a"
    if b"QA page compressed" not in archive.read_bytes():
        raise RuntimeError("Missing diagnostic marker")
    # Only the final executable needs the instrumented archive.
    env.update(WB_ENGINE_PROBE=out.name, WB_BUNDLE=str(root/"target/engineQA/BASIC-R.app"))
    subprocess.run(["scripts/package.sh"],cwd=root,env=env,check=True,pass_fds=(lease,))


if __name__ == "__main__":
    (root/"target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="engine-qa-",dir=root/"target") as tmp, \
            scratch.active(root, Path(tmp)) as lease:
        build(Path(tmp),lease)
