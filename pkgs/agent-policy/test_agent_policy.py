import io
import json
import os
import tempfile
import unittest

from agent_policy import (
    PASS,
    bash_verdict,
    claude_hook,
    decide,
)


class Dirs(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.plain = os.path.join(tmp.name, "plain")
        self.jj = os.path.join(tmp.name, "jj")
        os.makedirs(self.plain)
        os.makedirs(os.path.join(self.jj, ".jj"))

    def assertDenied(self, verdict, *fragments):
        self.assertEqual(verdict.decision, "deny")
        for fragment in fragments:
            self.assertIn(fragment, verdict.reason)


class NixTest(Dirs):
    def test_nix_build_with_no_link_passes(self):
        self.assertEqual(
            bash_verdict("nix build --no-link '.#foo'", self.plain), PASS
        )

    def test_nix_build_without_no_link_is_denied(self):
        for cmd in ("nix build '.#foo'", "ls && nix build '.#foo'"):
            with self.subTest(cmd=cmd):
                self.assertDenied(bash_verdict(cmd, self.plain), "--no-link")

    def test_unquoted_flake_ref_is_denied(self):
        self.assertDenied(
            bash_verdict(
                "nix build --no-link --print-out-paths .#foo", self.plain
            ),
            "Quote flake references",
        )
        self.assertDenied(
            bash_verdict("nix run .#generate-snapshots", self.plain),
            "Quote flake references",
        )

    def test_quoted_flake_refs_pass(self):
        for ref in (
            "'.#foo'",
            '".#foo"',
            "'.#nixosConfigurations.\"host\".config'",
        ):
            with self.subTest(ref=ref):
                self.assertEqual(
                    bash_verdict(f"nix run {ref}", self.plain), PASS
                )

    def test_unquoted_flake_ref_outside_nix_passes(self):
        self.assertEqual(bash_verdict("echo .#foo", self.plain), PASS)

    def test_nix_build_in_quotes_is_not_nix(self):
        self.assertEqual(
            bash_verdict("echo 'nix build .#foo'", self.plain), PASS
        )


class GitCommitTest(Dirs):
    def test_git_commit_in_jj_repo_is_denied(self):
        for cmd in (
            "git commit -m x",
            "git add a && git commit -m x",
            "git -c user.name=x commit",
        ):
            with self.subTest(cmd=cmd):
                self.assertDenied(bash_verdict(cmd, self.jj), "jj commit")

    def test_git_commit_outside_jj_passes(self):
        self.assertEqual(bash_verdict("git commit -m x", self.plain), PASS)

    def test_other_git_commands_pass(self):
        self.assertEqual(bash_verdict("git log --grep commit", self.jj), PASS)


class RepoFlagTest(Dirs):
    def test_redundant_flags_are_denied(self):
        for cmd in (
            f"git -C {self.plain} status",
            "git -C . status",
            f"jj -R {self.plain} log",
            f"jj --repository {self.plain} log",
            f"jj -R '{self.plain}' log",
        ):
            with self.subTest(cmd=cmd):
                self.assertDenied(bash_verdict(cmd, self.plain), "Redundant")

    def test_other_directories_pass(self):
        self.assertEqual(
            bash_verdict(f"git -C {self.jj} status", self.plain), PASS
        )


class ParseTest(Dirs):
    def test_unparseable_command_passes(self):
        self.assertEqual(bash_verdict("echo 'unterminated", self.plain), PASS)

    def test_env_assignments_are_skipped(self):
        self.assertDenied(
            bash_verdict("FOO=1 git commit", self.jj), "jj commit"
        )

    def test_newline_separates_commands(self):
        self.assertDenied(bash_verdict("ls\ngit commit", self.jj), "jj commit")


class ClaudeHookTest(Dirs):
    def run_hook(self, event):
        stderr = io.StringIO()
        code = claude_hook(io.StringIO(json.dumps(event)), stderr)
        return code, stderr.getvalue()

    def test_deny_exits_2_with_reason(self):
        code, stderr = self.run_hook(
            {
                "tool_name": "Bash",
                "tool_input": {"command": "git commit"},
                "cwd": self.jj,
            }
        )
        self.assertEqual(code, 2)
        self.assertIn("jj commit", stderr)

    def test_pass_prints_nothing(self):
        self.assertEqual(
            self.run_hook(
                {
                    "tool_name": "Bash",
                    "tool_input": {"command": "ls"},
                    "cwd": self.plain,
                }
            ),
            (0, ""),
        )

    def test_unknown_tool_passes(self):
        self.assertEqual(decide(None, {}, self.plain), PASS)


if __name__ == "__main__":
    unittest.main()
