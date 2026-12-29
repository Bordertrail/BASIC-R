"""Check the bundled Zig CLI without opening a GUI or loading a user profile."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class TerminalCli(unittest.TestCase):
    def setUp(self):
        sandbox = tempfile.TemporaryDirectory(prefix="命令 测试 ")
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name).resolve()
        self.bundle = Path(os.getenv("WB_BUNDLE", "dist/BASIC-R.app")).resolve()
        self.exe = self.bundle / "Contents/MacOS/BASIC-R"

    def invoke(self, *args, status=0, executable=None, overrides=None):
        home = str(self.root)
        env = dict(HOME=home, PATH="/usr/bin:/bin", LANG="en_US.UTF-8", CFFIXED_USER_HOME=home,
                   XDG_CONFIG_HOME=home, XDG_STATE_HOME=home, XDG_CACHE_HOME=home,
                   GHOSTTY_RESOURCES_DIR=str(self.root / "foreign"))
        env.update(overrides or {})
        process = subprocess.run([executable or self.exe, *args], cwd=self.root, env=env, text=True,
                                 timeout=15, capture_output=True)
        self.assertEqual(process.returncode, status, process.stderr[:400] + process.stdout[:200])
        return process.stdout

    def test_shell_integration_alias(self):
        alias = self.exe.with_name("ghostty")
        self.assertEqual(os.readlink(alias), "BASIC-R")
        self.assertEqual(self.invoke("+version", executable=alias), self.invoke("--version"))

    def test_actions(self):
        self.assertEqual(self.invoke("--version"), self.invoke("+version"))
        self.assertIn("+action", self.invoke("+help"))
        self.assertIn("copy_to_clipboard", self.invoke("+list-actions"))
        self.assertIn("alice blue", self.invoke("+list-colors"))
        self.assertIn("font-size", self.invoke("+show-config", "--default", "--no-pager"))
        self.invoke("+not-a-valid-action", status=1)
        self.invoke("+version", "+list-colors", status=1)

    @property
    def profile(self):
        return self.root / "Library/Application Support/dev.rustworkbench.app"

    def test_terminal_option_roundtrip(self):
        """Parse one override at a time and check non-default value output."""
        folder = self.root / "basic-r"
        folder.mkdir()
        profile = folder / "config.ghostty"
        (folder / "child.ghostty").write_text("title = 来自包含文件\n")
        (folder / "themes").mkdir()
        (folder / "themes/测试配色").write_text("foreground = 123456\n")
        canonical = {
            "font-synthetic-style": "no-bold,italic,bold-italic",
            "freetype-load-flags": "no-hinting,no-force-autohint,no-monochrome,autohint,light",
            "mouse-scroll-multiplier": "precision:2,discrete:2",
            "notify-on-command-finish-action": "bell,notify",
            "keybind": "ctrl+shift+f12=copy_to_clipboard:mixed",
            "key-remap": "left_ctrl=right_alt",
            "shell-integration-features": "cursor,no-sudo,no-title,no-ssh-env,no-ssh-terminfo,path",
            "command-palette-entry": 'title:"Test",action:"reset_font_size"',
            "vt-xt-checksum-extension": "negate,attributes,trim,no-undrawn,full",
            "bell-features": "system,no-audio,attention,title,no-border",
            "app-notifications": "clipboard-copy,no-config-reload",
        }
        colors = {"background", "foreground", "selection-foreground", "selection-background",
                  "cursor-color", "cursor-text", "unfocused-split-fill", "split-divider-color",
                  "search-foreground", "search-background", "search-selected-foreground",
                  "search-selected-background", "window-titlebar-background", "window-titlebar-foreground",
                  "macos-icon-ghost-color", "macos-icon-screen-color", "bold-color"}
        relative = {"background-image", "config-file", "custom-shader", "bell-audio-path", "gtk-custom-css"}
        fixture = Path(__file__).parent / "fixtures" / "terminal-options.ghostty"
        seen = set()
        for line in fixture.read_text().splitlines():
            if not line or line.startswith("#"):
                continue
            key, value = line.replace("@ROOT@", str(self.root)).split(" = ", 1)
            self.assertNotIn(key, seen)
            seen.add(key)
            with self.subTest(key=key):
                profile.write_text(f"{key} = {value}\n")
                self.invoke("+validate-config", "--config-file=" + str(profile))
                output = self.invoke("+show-config", "--no-pager").splitlines()
                expected = canonical.get(key, value)
                if key in colors:
                    expected = ",".join("#" + c for c in value.split(","))
                elif key in relative:
                    expected = str(folder / value)
                self.assertIn(f"{key} = {expected}", output)
                if key == "config-file":
                    self.assertIn("title = 来自包含文件", output)
                elif key == "theme":
                    self.assertIn("foreground = #123456", output)
        self.assertEqual(len(seen), 211)
        self.assertFalse((self.profile / "config.ghostty").exists())

    def test_file_exceptions(self):
        folder = self.root / "basic-r"
        folder.mkdir()
        profile = folder / "config.ghostty"
        flag = "--config-file=" + str(profile)
        for name, error in (("link", "NotImplemented"), ("_xdg-terminal-exec", "unknown field")):
            with self.subTest(key=name):
                profile.write_text(f"{name} = true\n")
                output = self.invoke("+validate-config", flag, status=1)
                self.assertIn(name, output)
                self.assertIn(error, output)
        # Config.zig resets the CLI-only flag after loading configuration files.
        profile.write_text("config-default-files = false\ntitle = CLI-only flag check\n")
        self.invoke("+validate-config", flag)
        lines = self.invoke("+show-config", "--no-pager", "--changes-only=false").splitlines()
        self.assertIn("config-default-files = true", lines)
        self.assertIn("title = CLI-only flag check", lines)

    def test_first_use(self):
        self.invoke("+version")
        self.invoke("+show-config", "--no-pager", "--default")
        self.invoke("+list-keybinds", "--default")
        self.assertFalse((self.profile / "config.ghostty").exists())
        self.assertIn("font-size = 13", self.invoke("+show-config", "--no-pager", "--changes-only=false"))
        self.assertEqual((self.profile / "config.ghostty").read_bytes(),
                         Path("resources/terminal.conf").read_bytes())

    def test_profile_order(self):
        xdg = self.root / "basic-r"
        xdg.mkdir()
        (xdg / "config").write_text("font-size = 17\n")
        self.assertIn("font-size = 17", self.invoke("+show-config", "--no-pager"))
        self.assertFalse((self.profile / "config.ghostty").exists())
        (xdg / "config.ghostty").write_text("font-size = 18\n")
        self.assertIn("font-size = 18", self.invoke("+show-config", "--no-pager"))
        self.profile.mkdir(parents=True, exist_ok=True)
        (self.profile / "config").write_text("font-size = 19\n")
        self.assertIn("font-size = 19", self.invoke("+show-config", "--no-pager"))
        (self.profile / "config.ghostty").write_text("font-size = 20\n")
        self.assertIn("font-size = 20", self.invoke("+show-config", "--no-pager"))
        (xdg / "config").unlink()
        (xdg / "config").symlink_to(self.profile / "config")
        self.invoke("+show-config", "--no-pager", status=1)
        self.assertEqual((self.profile / "config").read_text(), "font-size = 19\n")

    def test_relative_xdg_and_foundation_home(self):
        fake = self.root / "relative/basic-r"
        fake.mkdir(parents=True)
        (fake / "config").write_text("font-size = 21\n")
        other = self.root / "foundation"
        other.mkdir()
        output = self.invoke("+show-config", "--no-pager", "--changes-only=false", overrides={
            "CFFIXED_USER_HOME":str(other), "XDG_CONFIG_HOME":"relative"})
        self.assertIn("font-size = 13", output)
        self.assertFalse((self.profile / "config.ghostty").exists())
        self.assertEqual((other / self.profile.relative_to(self.root) / "config.ghostty").read_bytes(),
                         Path("resources/terminal.conf").read_bytes())

    def test_recursive_config_file(self):
        config = self.root / "入口 文件.ghostty"
        extra = self.root / "额外.ghostty"
        config.write_text("config-file = 额外.ghostty\n")
        extra.write_text("font-size = 14\n")
        arg = "--config-file=" + str(config)
        self.invoke("+validate-config", arg)
        self.assertFalse((self.profile / "config.ghostty").exists())
        extra.write_text("not-a-real-setting = 0\n")
        self.assertIn("not-a-real-setting", self.invoke("+validate-config", arg, status=1))

    def test_theme_search_uses_own_directory_and_resources(self):
        for directory in ("basic-r", "ghostty"):
            theme = self.root / directory / "themes" / ("测试 " + directory)
            theme.parent.mkdir(parents=True)
            theme.write_text("background = 888888\n")
        themes = self.invoke("+list-themes", "--plain", "--path")
        self.assertIn("测试 basic-r", themes)
        self.assertNotIn("测试 ghostty", themes)
        self.assertIn("Resources/ghostty/themes/", themes)


if __name__ == "__main__":
    unittest.main()
