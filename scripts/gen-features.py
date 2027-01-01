#!/usr/bin/env python3
"""Generate the feature poster (docs/brand/features.html). Render to PNG with:
   ./scripts/gen-features.py && ./scripts/render-features.sh
Edit the texts below: one verb and one short line per tile."""
import html, pathlib

ICONS = {
 "write": '<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/>',
 "db": '<rect x="3" y="3" width="18" height="18" rx="3"/><path d="M3 9h18"/><path d="M9 21V9"/>',
 "mic": '<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><path d="M12 19v3"/>',
 "web": '<circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3a14 14 0 0 1 0 18 14 14 0 0 1 0-18"/>',
 "lock": '<rect x="4" y="11" width="16" height="10" rx="2.5"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/>',
}

HEADLINE = ("Your notes stay yours.", "Share only what you choose.")
SUB = "One fast Mac app for pages, tables, meetings and the web."
TILES = [
 ("write", "Write", "Type / and build any page.", "Text, to-dos, tables, diagrams, equations."),
 ("db", "Organise", "One table, eight views.", "Board, calendar, timeline. ⌘P finds anything."),
 ("mic", "Meet", "Record. Get the minutes.", "Transcribed on your Mac, summed up by the AI you pick."),
]
PUBLISH = ("web", "Publish", "A discreet web page, when you want it.",
           ["Your own Cloudflare", "Secret link, HTTPS", "Never indexed", "Unpublish any time"],
           "your-name.workers.dev/", "k7Qm2xR9•••••")
PROTECT = ("lock", "Protect", "Lock what is private.", "Passphrase encryption. Automatic backups.")
FOOT = ["Plain Markdown files", "No NøteCraft account, no tracking", "Works offline", "AI only if you want it"]
NOTE = "macOS 11 or later · Apple silicon"

def svg(name, size=28):
    return (f'<svg width="{size}" height="{size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" '
            f'stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{ICONS[name]}</svg>')

CSS = """
*{box-sizing:border-box;margin:0;padding:0}
body{width:1600px;height:900px;background:#F6F4F1;font-family:-apple-system,"SF Pro Display","Helvetica Neue",Helvetica,Arial,sans-serif;color:#1D1C1A;overflow:hidden;padding:52px 64px 0}
header{display:flex;justify-content:space-between;align-items:flex-start;height:190px}
h1{font-size:62px;line-height:1.08;letter-spacing:-2px;font-weight:800}
h1 span{display:block;color:#E2672C}
.brand{display:flex;flex-direction:column;align-items:flex-end;gap:14px;text-align:right}
.name{display:flex;align-items:center;gap:14px;font-size:30px;font-weight:800;letter-spacing:-.5px}
.name img{width:60px;height:60px}
.sub{font-size:19px;color:#6F6A63;max-width:340px;line-height:1.4}
.grid{display:grid;grid-template-columns:repeat(3,1fr);grid-template-rows:268px 268px;gap:22px;margin-top:12px}
.card{background:#fff;border-radius:28px;padding:32px 34px;display:flex;flex-direction:column}
.verb{display:flex;align-items:center;gap:12px;font-size:19px;font-weight:700;color:#E2672C}
h2{font-size:32px;line-height:1.15;letter-spacing:-.8px;font-weight:750;margin-top:auto}
p{font-size:18px;color:#6F6A63;margin-top:12px;line-height:1.4}
.publish{grid-column:span 2;background:#1D1C1A;color:#fff}
.publish h2{font-size:42px;letter-spacing:-1.2px}
.url{display:inline-flex;align-self:flex-start;align-items:center;gap:10px;margin-top:20px;background:#34322E;border-radius:999px;padding:11px 20px;font:17px ui-monospace,Menlo,monospace;color:#B9B3AA}
.url b{color:#fff;font-weight:600}
.facts{display:flex;gap:26px;margin-top:18px;font-size:17px;color:#D8D3CA}
.facts span:before{content:"✓";color:#E2672C;font-weight:700;margin-right:8px}
footer{display:flex;justify-content:center;gap:44px;margin-top:30px;font-size:18px;font-weight:600}
footer span+span{position:relative}
footer span+span:before{content:"";position:absolute;left:-25px;top:9px;width:5px;height:5px;border-radius:50%;background:#E2672C}
.note{text-align:center;font-size:14px;color:#9A948B;margin-top:12px}
"""

def verb(icon, name):
    return f'<div class="verb">{svg(icon)}<span>{name}</span></div>'

def tile(icon, name, title, text, cls=""):
    return f'<div class="card{cls}">{verb(icon, name)}<h2>{html.escape(title)}</h2><p>{html.escape(text)}</p></div>'

def page():
    icon, name, title, facts, host, secret = PUBLISH
    publish = (f'<div class="card publish">{verb(icon, name)}<h2>{title}</h2>'
               f'<div class="url">{svg("lock", 18)}<span>{host}<b>{secret}</b></span></div>'
               f'<div class="facts">{"".join(f"<span>{f}</span>" for f in facts)}</div></div>')
    return (f'<!doctype html><meta charset="utf-8"><title>NøteCraft</title><style>{CSS}</style>'
            f'<header><h1>{HEADLINE[0]}<span>{HEADLINE[1]}</span></h1><div class="brand">'
            f'<div class="name"><img src="../../assets/icon.svg" alt="">NøteCraft</div>'
            f'<div class="sub">{SUB}</div></div></header>'
            f'<div class="grid">{"".join(tile(*t) for t in TILES)}{publish}{tile(*PROTECT)}</div>'
            f'<footer>{"".join(f"<span>{f}</span>" for f in FOOT)}</footer><div class="note">{NOTE}</div>')

out = pathlib.Path(__file__).resolve().parent.parent / "docs" / "brand"
out.mkdir(parents=True, exist_ok=True)
(out / "features.html").write_text(page(), encoding="utf-8")
print("wrote", out / "features.html")
