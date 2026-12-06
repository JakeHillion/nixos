#!/usr/bin/env python3
"""Deterministic policy for coding agents' tool calls.

Each call is either denied with a reason the agent can act on, or passed on
to the agent's own permission checks.
"""

import argparse
import json
import os
import shlex
import sys
from dataclasses import dataclass


@dataclass(frozen=True)
class Verdict:
    decision: str
    reason: str = ""


PASS = Verdict("pass")


def deny(reason):
    return Verdict("deny", reason)


PUNCTUATION = "();<>|&\n"


def parse(command):
    """Split a shell command into the argv of each simple command.

    Returns None when the command can't be tokenised, such as with an
    unterminated quote.
    """
    lexer = shlex.shlex(command, posix=True, punctuation_chars=PUNCTUATION)
    lexer.whitespace = " \t\r"
    lexer.whitespace_split = True
    # shlex would otherwise end a word at the # of a flake reference.
    lexer.commenters = ""
    try:
        tokens = list(lexer)
    except ValueError:
        return None

    commands = [[]]
    for token in tokens:
        if all(c in PUNCTUATION for c in token):
            if "<" not in token and ">" not in token:
                commands.append([])
        else:
            commands[-1].append(token)

    argvs = []
    for argv in commands:
        while argv and "=" in argv[0] and not argv[0].startswith("="):
            argv = argv[1:]
        if argv:
            argvs.append(argv)
    return argvs


def has_unquoted_flake_ref(command):
    quote = None
    escaped = False
    for i, c in enumerate(command):
        if escaped:
            escaped = False
        elif quote:
            if c == quote:
                quote = None
            elif c == "\\" and quote == '"':
                escaped = True
        elif c == "\\":
            escaped = True
        elif c in "'\"":
            quote = c
        elif c == "#" and i > 0 and command[i - 1] == ".":
            return True
    return False


def nix_subcommand(argv):
    if argv[0] == "nix" and len(argv) > 1:
        return argv[1]
    return None


GIT_OPTIONS_WITH_VALUE = {
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
}


def git_subcommand(argv):
    args = iter(argv[1:])
    for arg in args:
        if arg in GIT_OPTIONS_WITH_VALUE:
            next(args, None)
        elif not arg.startswith("-"):
            return arg
    return None


def repo_flag_paths(argv):
    if argv[0] == "git":
        flags = {"-C"}
    elif argv[0] == "jj":
        flags = {"-R", "--repository"}
    else:
        return []

    paths = []
    for i, arg in enumerate(argv):
        if arg in flags and i + 1 < len(argv):
            paths.append(argv[i + 1])
    return paths


def bash_verdict(command, cwd):
    commands = parse(command)
    if commands is None:
        return PASS

    nix_build_or_run = False
    for argv in commands:
        sub = nix_subcommand(argv)
        if sub in ("build", "run"):
            nix_build_or_run = True
        if sub == "build" and "--no-link" not in argv:
            return deny(
                "Run nix build with --no-link, so it leaves no result "
                "symlink behind."
            )

        if (
            argv[0] == "git"
            and git_subcommand(argv) == "commit"
            and os.path.isdir(os.path.join(cwd, ".jj"))
        ):
            return deny(
                "This repository uses Jujutsu (jj), not Git. Use 'jj commit "
                "-m \"...\"' instead of 'git commit'. DO NOT use 'jj "
                "describe', it is not a replacement for 'git commit'. See the "
                "jj skill for the full workflow."
            )

        for path in repo_flag_paths(argv):
            resolved = os.path.realpath(
                os.path.join(cwd, os.path.expanduser(path))
            )
            if resolved == os.path.realpath(cwd):
                return deny(
                    "Redundant -C/-R flag: the path is already the working "
                    "directory. Run the command without it."
                )

    if nix_build_or_run and has_unquoted_flake_ref(command):
        return deny(
            "Quote flake references, like '.#attr', so the shell passes "
            "them through unchanged."
        )

    return PASS


def decide(tool, tool_input, cwd):
    if tool == "bash":
        return bash_verdict(tool_input.get("command", ""), cwd)
    return PASS


CLAUDE_TOOLS = {"Bash": "bash"}


def claude_hook(stdin, stderr):
    event = json.load(stdin)
    tool = CLAUDE_TOOLS.get(event.get("tool_name"))
    verdict = decide(
        tool, event.get("tool_input", {}), event.get("cwd") or os.getcwd()
    )

    if verdict.decision == "deny":
        stderr.write(verdict.reason)
        return 2
    return 0


def main():
    parser = argparse.ArgumentParser(prog="agent-policy")
    parser.add_argument("adapter", choices=["claude-hook"])
    parser.parse_args()
    sys.exit(claude_hook(sys.stdin, sys.stderr))


if __name__ == "__main__":
    main()
