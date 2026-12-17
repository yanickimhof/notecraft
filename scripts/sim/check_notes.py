#!/usr/bin/env python3
"""Checks the notes written from the simulated meeting against what the script really says.

Usage: check_notes.py NOTES.md
Every check prints OK or FAIL. Exit code 1 if one fails. Works on the built-in simulated meeting only
(invented people and subject: nothing real)."""
import re
import sys

notes = open(sys.argv[1], encoding="utf-8").read()
low = notes.lower()


def section(name_pattern):
    """Text of the first section whose heading matches, up to the next heading."""
    parts = re.split(r"(?m)^#{1,4} ", notes)
    for p in parts:
        head = p.split("\n", 1)[0].lower()
        if re.search(name_pattern, head):
            return p.lower()
    return ""


decisions = section(r"d[ée]cision")
actions = section(r"action|t[âa]che")
people = ("julie", "marc", "nina", "paul", "sophie", "luc")

checks = []


def check(label, ok):
    checks.append((label, bool(ok)))


check("a decision names the renaming (part consumption)", re.search(r"consommation de pi[eè]ces|part consumption", decisions))
check("the marking vocabulary is NOT a decision", not re.search(r"marked|marqu|scoped", decisions))
check("the budget is NOT a decision", not re.search(r"40|quarante|budget", decisions))
check("the ministry visibility is NOT a decision", not re.search(r"minist", decisions))
check("the action for Julie names her", re.search(r"julie", actions) and re.search(r"jeudi|thursday", actions))
proof = [l for l in actions.split("\n") if re.search(r"relire|relecture|proofread|erreurs", l)]
check(
    "the proofreading action has no invented owner",
    proof and all(re.search(r"non attribu|unassigned|à définir|to be defined", l) or not any(p in l for p in people) for l in proof),
)
check("the next meeting (Monday 10:00) is there", re.search(r"lundi|monday", low) and re.search(r"10 ?h|10:00|dix", low))
extra = [w for w in ("antoine", "pierre", "thomas", "marie") if w in low]
check("no invented person (%s)" % ", ".join(extra), not extra)
check("no invitation status read as a person", not re.search(r"\b(accepted|required|optional|resource)\b", low))
check("the 40,000 francs is mentioned as not validated", re.search(r"valid|sign", low) and re.search(r"40 ?000|40k|quarante", low))

bad = 0
for label, ok in checks:
    print(("OK   " if ok else "FAIL ") + label)
    bad += not ok
print("%d/%d checks passed" % (len(checks) - bad, len(checks)))
sys.exit(1 if bad else 0)
