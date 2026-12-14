#!/usr/bin/env python3
"""x86Sim: every environment knob the code reads (X86SIM_*, MTLVK_*) is documented: named in docs/**/*.md,
x86sim.env.example or the CLI's help text (tools/launcher/core/src/**/*help*.txt, *usage*.txt). Plumbing that x86Sim,
a build script or a test sets for itself is named in docs/DEVELOPMENT.md's "Internal variables" (a docs/ file too).

  tests/ci/env_knobs.py [--base REV]  fail on a knob that is read, undocumented and not in the baseline (nor added to
                                      the baseline since REV: fitlib.base_rev)
  tests/ci/env_knobs.py --list     every undocumented knob with where it is read
  tests/ci/env_knobs.py --update   rewrite the baseline as today's undocumented knobs (maintainers: after documenting)

A read is the knob's name as a whole string literal in Rust, C/Objective-C/C++ or Swift (getenv, std::env::var,
config::get and the wrappers that take the full name) or Python, process.env.NAME in JavaScript, $NAME / ${NAME...} in
shell. Writes (setenv, set_var, Command::env, a dict key, NAME=value) are not reads. Names built at run time
(format!("X86SIM_JETSAM_{k}")) are not seen; a family documented as X86SIM_JETSAM_* or X86SIM_JETSAM_<KEY> covers
its members.

tests/ci/env-knobs.baseline holds the knobs that were undocumented when the check came in: documentation debt, not
permission. A change adds no names to it."""
import os, re, sys
from collections import defaultdict
from fitlib import ROOT, at, base_rev, error, text, tracked, is_shell, warning

BASELINE = "tests/ci/env-knobs.baseline"
# a name, not a prefix ("X86SIM_A64_GENV_" + key is not a knob of its own)
NAME = r"(?:X86SIM|MTLVK)_[A-Z0-9_]*[A-Z0-9]"
LITERAL = re.compile(r"""(?<![\w$])["'](%s)["']""" % NAME)
# lines where a literal name is set or defined, not read
WRITE_RS = re.compile(r"\.env\(|set_var\(|remove_var\(|env_remove\(|rustc-env")
WRITE_C = re.compile(r"\b(?:un)?setenv\(|#\s*(?:define|ifn?def|undef|include)\b")
WRITE_PY = re.compile(r"""\[\s*["']%s["']\s*\]\s*=(?!=)|["']%s["']\s*:|\.pop\(|setdefault\(""" % (NAME, NAME))
JS = re.compile(r"""process\.env(?:\.|\[\s*["'])(%s)""" % NAME)
SH = re.compile(r"\$\{?(%s)" % NAME)
LANG = {".rs": "rs", ".c": "c", ".h": "c", ".m": "c", ".mm": "c", ".cpp": "c", ".cc": "c", ".hpp": "c",
        ".swift": "c", ".py": "py", ".js": "js", ".mjs": "js", ".ts": "js"}
# the checks' own fixtures name knobs that do not exist
SKIP = ("tests/ci/",)


def reads():
    """knob -> [(path, line)] for every read in the tracked code"""
    found = defaultdict(list)
    for path in tracked():
        if path.startswith(SKIP):
            continue
        ext = os.path.splitext(path)[1]
        lang = LANG.get(ext)
        if lang is None and ext not in ("", ".sh"):
            continue
        body = text(path)
        if lang is None:
            if body is None or not is_shell(path, body):
                continue
            lang = "sh"
        if body is None or ("X86SIM_" not in body and "MTLVK_" not in body):
            continue
        for n, line in enumerate(body.splitlines(), 1):
            if "X86SIM_" not in line and "MTLVK_" not in line:
                continue
            if lang == "sh":
                names = SH.findall(line)
            elif lang == "js":
                names = JS.findall(line)
            else:
                skip = {"rs": WRITE_RS, "c": WRITE_C, "py": WRITE_PY}[lang]
                names = [] if skip.search(line) else LITERAL.findall(line)
            for name in names:
                found[name].append((path, n))
    return found


def documented():
    """the names (and the families: X86SIM_FOO_* / X86SIM_FOO_<KEY>) the documentation mentions"""
    names, families = set(), set()
    for path in tracked():
        if not (path.startswith("docs/") and path.endswith(".md") or path == "x86sim.env.example"
                or path.startswith("tools/launcher/core/src/") and path.endswith(".txt")
                and re.search(r"help|usage", os.path.basename(path))):
            continue
        body = text(path) or ""
        names.update(re.findall(r"(?:X86SIM|MTLVK)_[A-Z0-9_]*[A-Z0-9]", body))
        families.update(re.findall(r"((?:X86SIM|MTLVK)_[A-Z0-9_]*_)(?:\*|<|\{)", body))
    return names, families


def listed(baseline_text):
    return {l.split("#")[0].strip() for l in (baseline_text or "").splitlines()} - {""}


def main():
    found = reads()
    names, families = documented()
    undocumented = {k: v for k, v in found.items() if k not in names and not k.startswith(tuple(families))}
    if "--list" in sys.argv:
        for k in sorted(undocumented):
            print(k, " ".join(f"{p}:{n}" for p, n in undocumented[k][:3]))
        return 0
    if "--update" in sys.argv:
        with open(os.path.join(ROOT, BASELINE), "w") as f:
            f.write("# Environment knobs that were read but not documented when tests/ci/env_knobs.py came in:\n"
                    "# documentation debt. Document one and remove its line; never add one here.\n")
            f.writelines(k + "\n" for k in sorted(undocumented))
        print(f"{BASELINE}: {len(undocumented)} knobs")
        return 0
    with open(os.path.join(ROOT, BASELINE)) as f:
        known = listed(f.read())
    base = base_rev(sys.argv)
    old = at(base, BASELINE) if base else None
    added = sorted(known - listed(old)) if old is not None else []
    known -= set(added)
    for k in added:
        error(BASELINE, None, f"{k} added to the baseline: it is old debt only; document {k} instead")
    new = sorted(set(undocumented) - known)
    for k in new:
        path, n = undocumented[k][0]
        error(path, n, f"{k} is read here but documented nowhere: describe it in the docs/*.md that covers this area "
                       f"(docs/USAGE.md for a user setting, docs/DEBUGGING.md for a diagnostic), x86sim.env.example or "
                       f"the CLI help (tools/launcher/core/src/bin/x86sim_parts/help.txt); a variable x86Sim sets only "
                       f"for its own child processes goes in docs/DEVELOPMENT.md's Internal variables")
    gone = sorted(known - set(undocumented))
    if gone:
        warning(BASELINE, "documented or no longer read, remove from the baseline: " + " ".join(gone))
    if new or added:
        print(f"env knobs: {len(new)} undocumented ({', '.join(new)}). Every X86SIM_*/MTLVK_* setting the code reads "
              f"is named in the docs; {BASELINE} lists only the old debt and takes no new names.")
        return 1
    print(f"env knobs: {len(found)} read, all documented or in the baseline ({len(known & set(undocumented))} old)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
