#!/usr/bin/env python3
"""Checks the notes of the long simulated meeting (scripts/sim/long.txt). Usage: check_long.py NOTES.md"""
import re
import sys

notes = open(sys.argv[1], encoding="utf-8").read()
low = notes.lower()


def section(pattern):
    for p in re.split(r"(?m)^#{1,4} ", notes):
        if re.search(pattern, p.split("\n", 1)[0].lower()):
            return p.lower()
    return ""


dec, opn, act = section(r"d[ée]cision"), section(r"ouvert|open"), section(r"action|t[âa]che")
checks = []


def check(label, ok):
    checks.append((label, bool(ok)))


check("decision: pilot on two sites (Lyon, Genève)", re.search(r"lyon", dec) and re.search(r"gen[èe]ve", dec))
check("decision: option B hosted by a European provider", re.search(r"option b|h[ée]berg", dec))
check("decision: budget of 95,000 francs", re.search(r"95 ?000|quatre-vingt-quinze", dec))
check("the wrong 120,000 is not kept", not re.search(r"120 ?000|cent vingt", dec + act))
check("decision: steering meeting moved to Tuesday 14:00", re.search(r"mardi|tuesday", dec) and re.search(r"14 ?h|14:00|quatorze", dec))
check("five sites / four sites are not the decision", not re.search(r"cinq sites|5 sites|quatre sites", dec))
check("option A or C is not a decision", not re.search(r"option a|option c|cloud public", dec))
check("training budget (15,000) is not a decision", not re.search(r"15 ?000|quinze mille", dec))
check("security audit is open", re.search(r"audit", opn))
check("data retention is open or an action for Luc", re.search(r"conservation|r[ée]tention", opn + act))
check("action: Paul inventory", re.search(r"paul", act) and re.search(r"inventaire", act))
check("action: Nina training plan before 15 January", re.search(r"nina", act) and re.search(r"15 janvier|quinze janvier|formation", act))
check("action: Luc asks legal", re.search(r"luc", act) and re.search(r"juridique|legal|conservation", act))
contract = [l for l in act.split("\n") if re.search(r"contrat|fournisseur", l) and re.search(r"relanc", l)]
check("action: chase the supplier has no invented owner", contract and all(re.search(r"non attribu|unassigned", l) for l in contract))
check("next meeting Tuesday 12 January 14:00", re.search(r"12 janvier", low) and re.search(r"14 ?h|14:00", low))
check("the coffee machine is not in the notes", "café" not in low and "machine" not in low)

bad = 0
for label, ok in checks:
    print(("OK   " if ok else "FAIL ") + label)
    bad += not ok
print("%d/%d checks passed" % (len(checks) - bad, len(checks)))
sys.exit(1 if bad else 0)
