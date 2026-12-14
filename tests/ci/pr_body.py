#!/usr/bin/env python3
"""x86Sim: a pull request's description keeps the template's checklist (.github/pull_request_template.md).

A warning, never a failure: it reminds a contributor (an agent especially) that the checklist exists. Maintainers
(the author's association OWNER / MEMBER / COLLABORATOR) are not reminded. Runs only in a pull_request run of
GitHub Actions (the description comes from the event, $GITHUB_EVENT_PATH); elsewhere, and before the template
exists, it does nothing."""
import json, os, re, sys
from fitlib import ROOT, warning

TEMPLATE = ".github/pull_request_template.md"
ITEM = re.compile(r"^\s*[-*]\s*\[[ xX]\]\s*(.+?)\s*$", re.M)


def key(item):
    """an item's words, so a ticked box, markdown or reflowed text still match"""
    return " ".join(re.findall(r"\w+", item.lower()))[:60]


def main():
    ev = os.environ.get("GITHUB_EVENT_PATH")
    path = os.path.join(ROOT, TEMPLATE)
    if os.environ.get("GITHUB_EVENT_NAME") != "pull_request" or not ev or not os.path.isfile(path):
        return 0
    with open(ev) as f:
        pr = json.load(f).get("pull_request") or {}
    if pr.get("author_association") in ("OWNER", "MEMBER", "COLLABORATOR"):
        return 0
    with open(path) as f:
        want = {key(i) for i in ITEM.findall(f.read())}
    body = " ".join(key(i) for i in ITEM.findall(pr.get("body") or ""))
    missing = sorted(k for k in want if k not in body)
    if want and missing:
        warning(TEMPLATE, f"the pull request's description is missing {len(missing)} of the template's "
                          f"{len(want)} checklist items: copy the checklist from {TEMPLATE} into it and tick what "
                          f"applies")
        print(f"pr body: {len(missing)} checklist item(s) missing (warning only)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
