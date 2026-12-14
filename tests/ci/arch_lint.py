#!/usr/bin/env python3
"""x86Sim: architecture rules, "only these files may do X" (tests/ci/arch-rules.toml).

  tests/ci/arch_lint.py [--base REV]  fail on a match outside a rule's allowed files; files allowed since REV are
                                      warnings (a reviewer's call)
  tests/ci/arch_lint.py --sites    every match, allowed or not (to review a rule's allowlist)

Each [[rule]] has a name, a regex (Python syntax, matched per line), the files it applies to (globs; * crosses
directories), the files allowed to match (allow, each with a comment saying why) and what to do instead (fix)."""
import fnmatch, os, re, sys, tomllib
from fitlib import ROOT, at, base_rev, error, is_shell, text, tracked, warning

RULES = "tests/ci/arch-rules.toml"
# comments: a rule is about what the code does, not what its comments mention (a whole-line comment, or a trailing
# "# ..." / "// ..." after whitespace)
COMMENT = re.compile(r"\s*(?:#(?!!)|//|/\*|\*|--)")
TRAILING = re.compile(r"\s(?:#|//)\s.*$")


def applies(path, globs):
    return any(g == "shell" and is_shell(path) or fnmatch.fnmatchcase(path, g) for g in globs)


def main():
    with open(os.path.join(ROOT, RULES), "rb") as f:
        rules = tomllib.load(f)["rule"]
    files = tracked()
    base = base_rev(sys.argv)
    old = at(base, RULES) if base else None
    # the files each rule allowed before the change (None: nothing to compare with)
    allowed_before = {r["name"]: set(r.get("allow", [])) for r in tomllib.loads(old)["rule"]} if old else None
    bad = 0
    for rule in rules:
        if allowed_before is not None:
            for path in sorted(set(rule.get("allow", [])) - allowed_before.get(rule["name"], set())):
                warning(RULES, f"[{rule['name']}] {path} newly allowed: reviewer, check its reason ({rule['fix']})")
        rx = re.compile(rule["pattern"])
        allow = set(rule.get("allow", []))
        exclude = rule.get("exclude", [])
        seen = set()
        for path in files:
            if not applies(path, rule["files"]) or applies(path, exclude):
                continue
            body = text(path)
            if body is None or not rx.search(body):
                continue
            for n, line in enumerate(body.splitlines(), 1):
                if COMMENT.match(line) or not rx.search(TRAILING.sub("", line)):
                    continue
                seen.add(path)
                if "--sites" in sys.argv:
                    print(f"{rule['name']}: {'allowed ' if path in allow else ''}{path}:{n}: {line.strip()[:140]}")
                elif path not in allow:
                    bad += 1
                    error(path, n, f"[{rule['name']}] {rule['fix']}")
        for path in sorted(allow - seen):
            warning(RULES, f"[{rule['name']}] {path} no longer matches: remove it from the rule's allow list")
    if bad:
        print(f"architecture rules: {bad} match(es) outside the files allowed to do this. Use the shared helper the "
              f"message names; if this file really is a new legitimate site, add it to {RULES} with a comment saying "
              f"why (the reviewer decides).")
        return 1
    print(f"architecture rules: {len(rules)} rules, no new sites")
    return 0


if __name__ == "__main__":
    sys.exit(main())
