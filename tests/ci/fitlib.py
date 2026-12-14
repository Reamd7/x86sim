"""x86Sim: what the change-fit checks (tests/ci/fit.sh) share: the repository's tracked files and how a finding is
reported (a GitHub annotation in Actions, file:line elsewhere)."""
import os, re, subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
GITHUB = os.environ.get("GITHUB_ACTIONS") == "true"


def git(*args):
    return subprocess.run(["git", "-C", ROOT, *args], capture_output=True, text=True, check=True).stdout


def tracked():
    """the tracked files x86Sim owns (submodules and vendored trees under external/ are not checked)"""
    return [p for p in git("ls-files", "-z").split("\0") if p and not p.startswith("external/")
            and os.path.isfile(os.path.join(ROOT, p))]


def text(path):
    """a tracked file's text, or None for a binary one"""
    with open(os.path.join(ROOT, path), "rb") as f:
        data = f.read()
    if b"\0" in data[:8192]:
        return None
    return data.decode("utf-8", "replace")


SHEBANG = re.compile(r"#!\s*/\S*(?:env\s+)?(?:ba|z|da)?sh\b")


def is_shell(path, body=None):
    """a shell script: .sh, or an executable text file whose first line runs sh/bash"""
    if path.endswith(".sh"):
        return True
    if os.path.splitext(path)[1]:
        return False
    body = text(path) if body is None else body
    return body is not None and SHEBANG.match(body) is not None


def _escape(s, prop=False):
    """a workflow command's data (and property) escaping: what a file holds cannot end the command or start another"""
    s = str(s).replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    return s.replace(":", "%3A").replace(",", "%2C") if prop else s


def _annotate(kind, path, line, msg):
    loc = (f" file={_escape(path, True)}" if path else "") + (f",line={line}" if path and line else "")
    print(f"::{kind}{loc}::{_escape(msg)}")


def error(path, line, msg):
    """one finding: an annotation on the pull request's diff in Actions, path:line: msg on a terminal"""
    if GITHUB:
        _annotate("error", path, line, msg)
    else:
        print(f"{path}{':%d' % line if line else ''}: {msg}")


def warning(path, msg):
    if GITHUB:
        _annotate("warning", path, None, msg)
    else:
        print(f"warning: {path + ': ' if path else ''}{msg}")


def base_rev(argv):
    """what the change is compared with: --base REV; a pull_request run's base; nothing in another Actions run; else
    the merge base with origin/main (None when there is none)"""
    if "--base" in argv:
        return argv[argv.index("--base") + 1]
    event = os.environ.get("GITHUB_EVENT_NAME")
    if event == "pull_request":
        return "HEAD^1"  # actions/checkout's merge commit: its first parent is the base branch
    if event:
        return None  # a push: its pull request was compared (and its notes, the description, are not here)
    try:
        return git("merge-base", "HEAD", "origin/main").strip()
    except subprocess.CalledProcessError:
        return None


def at(rev, path):
    """a file as it is at rev (None when it is not there)"""
    try:
        return git("show", f"{rev}:{path}")
    except subprocess.CalledProcessError:
        return None
