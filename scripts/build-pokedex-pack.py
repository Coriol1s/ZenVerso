#!/usr/bin/env python3
"""Render all 1,025 Pokémon greyscale Pokédex sleep-screen plates (1236x1648, PW5)
based on dmellok/eink-screens's kindle-sheet layout, using local PokeAPI/api-data
and PokeAPI/sprites clones. Output is a 16-level greyscale PNG zip well under 100 MB.
"""
import argparse
import html
import io
import json
import multiprocessing as mp
import os
import re
import sys
import time
import zipfile
from PIL import Image
from playwright.sync_api import sync_playwright

SCRATCH = os.environ.get("POKEDEX_WORK_DIR") or os.path.dirname(os.path.abspath(__file__))
API_ROOT = os.path.join(SCRATCH, "api-data", "data", "api", "v2")
SPRITES_ROOT = os.path.join(SCRATCH, "sprites", "sprites")
FONTS_ROOT = os.path.join(SCRATCH, "fonts")

W, H = 1236, 1648

TYPE_ORDER = [
    "normal", "fire", "water", "electric", "grass", "ice", "fighting", "poison",
    "ground", "flying", "psychic", "bug", "rock", "ghost", "dragon", "dark", "steel", "fairy",
]
GEN_ROMAN = {
    "generation-i": "I", "generation-ii": "II", "generation-iii": "III",
    "generation-iv": "IV", "generation-v": "V", "generation-vi": "VI",
    "generation-vii": "VII", "generation-viii": "VIII", "generation-ix": "IX",
}
VG_LABEL = {
    "scarlet-violet": "SCARLET / VIOLET",
    "sword-shield": "SWORD / SHIELD",
    "brilliant-diamond-shining-pearl": "BD / SP",
    "legends-arceus": "LEGENDS ARCEUS",
    "ultra-sun-ultra-moon": "US / UM",
    "sun-moon": "SUN / MOON",
    "omega-ruby-alpha-sapphire": "OR / AS",
    "x-y": "X / Y",
    "black-2-white-2": "BLACK 2 / WHITE 2",
    "black-white": "BLACK / WHITE",
    "heartgold-soulsilver": "HG / SS",
    "platinum": "PLATINUM",
    "diamond-pearl": "DIAMOND / PEARL",
    "emerald": "EMERALD",
    "ruby-sapphire": "RUBY / SAPPHIRE",
    "firered-leafgreen": "FR / LG",
    "crystal": "CRYSTAL",
    "gold-silver": "GOLD / SILVER",
    "yellow": "YELLOW",
    "red-blue": "RED / BLUE",
    "lets-go-pikachu-lets-go-eevee": "LET'S GO",
}
VG_PRIORITY = list(VG_LABEL.keys())

STAT_KEYS = [
    ("hp", "HP"), ("attack", "ATTACK"), ("defense", "DEFENSE"),
    ("special-attack", "SP.ATK"), ("special-defense", "SP.DEF"), ("speed", "SPEED"),
]
EV_LABEL = {
    "hp": "HP", "attack": "ATK", "defense": "DEF",
    "special-attack": "SP.ATK", "special-defense": "SP.DEF", "speed": "SPEED",
}
GROWTH = {
    "medium": "MEDIUM", "medium-slow": "MED.SLOW", "slow": "SLOW", "fast": "FAST",
    "slow-then-very-fast": "ERRATIC", "fast-then-very-slow": "FLUCTUATING",
}

CSS = r"""
@font-face{font-family:PS2P;src:url('file://%(fonts)s/PressStart2P-Regular.ttf')}
@font-face{font-family:VT;src:url('file://%(fonts)s/VT323-Regular.ttf')}
*{box-sizing:border-box;margin:0;padding:0}
html,body{width:1236px;height:1648px;background:#000;overflow:hidden}
body{position:relative;font-family:PS2P;color:#000;-webkit-font-smoothing:antialiased}
.ab{position:absolute}
.dev{left:22px;top:22px;width:1192px;height:1604px;background:#e8e8e8;border-radius:12px}
.lens{left:52px;top:44px;width:96px;height:96px;border:7px solid #000;border-radius:50%%;background:#fff}
.pupil{left:76px;top:68px;width:48px;height:48px;border-radius:50%%;background:#000}
.glint{left:82px;top:74px;width:16px;height:16px;border-radius:50%%;background:#fff}
.led{top:50px;width:18px;height:18px;border-radius:50%%;border:3px solid #000}
.led.on{background:#000}
.title{right:52px;top:74px;font-size:34px;letter-spacing:2px;line-height:1}
.main{position:absolute;left:48px;top:156px;width:1140px;height:1444px;display:flex;flex-direction:column}
.top{display:flex;gap:16px}
.left{width:612px;flex:none;display:flex;flex-direction:column}
.bezel{position:relative;height:526px;background:#777;border-radius:20px}
.screen{position:absolute;left:18px;top:18px;width:576px;height:460px;background:#fff;border-radius:10px;overflow:hidden}
.no{position:absolute;left:20px;top:16px;font-size:20px;line-height:1}
.gen{position:absolute;right:20px;top:16px;font-size:20px;line-height:1}
.spr{position:absolute;left:118px;top:34px;width:340px;height:340px;object-fit:contain;image-rendering:pixelated;filter:grayscale(1) contrast(1.12) brightness(1.12)}
.spr.art{image-rendering:auto;filter:grayscale(1) contrast(1.15)}
.nm{position:absolute;left:12px;right:12px;top:372px;text-align:center;font-size:%(nm_fs)spx;letter-spacing:%(nm_ls)spx;line-height:1;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.genus{position:absolute;left:12px;right:12px;top:408px;text-align:center;font-family:VT;font-size:35px;line-height:1;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.bdot{position:absolute;left:26.5px;top:490px;width:20px;height:20px;border-radius:50%%;background:#fff}
.dash{position:absolute;top:498px;width:46px;height:5px;background:#fff}
.badges{display:flex;justify-content:center;gap:12px;margin-top:14px}
.badge{height:40px;background:#000;color:#fff;border-radius:6px;font-size:17px;letter-spacing:2px;line-height:1;padding:0 20px 1px 20px;display:flex;align-items:center;white-space:nowrap}
.badges.tall .badge{height:43px;padding-bottom:4px}
.badges.tall.wrapped .badge{height:60px;align-items:flex-start;padding-top:11px}
.badge.wrap{flex:1 1 0;min-width:0;display:block;position:relative;padding:0}
.badge.wrap .star{position:absolute;left:20px;top:11px;margin:0}
.badge.wrap .star svg{width:16.2px;height:15.1px}
.badge.wrap .bt{position:absolute;left:20px;top:34px}
.star{display:inline-block;width:19px;height:17px;position:relative;margin-right:19px}
.star svg{position:absolute;left:0px;top:3px}
.right{flex:1;display:flex;flex-direction:column;gap:14px;min-width:0}
.pan{background:#fff;border:5px solid #000;border-radius:14px;position:relative;min-width:0}
.ph{display:flex;justify-content:space-between;align-items:baseline;gap:8px}
.pt{font-size:19px;letter-spacing:1px;line-height:1;white-space:nowrap}
.pr{font-size:14px;letter-spacing:1.5px;line-height:1;text-align:right;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.stats{flex:1;padding:13px 16px 16px 16px;display:flex;flex-direction:column}
.srows{flex:1;display:flex;flex-direction:column;justify-content:space-between;margin-top:14px}
.srow{display:flex;align-items:center;height:17px}
.sl{width:120px;font-size:14px;line-height:1;white-space:nowrap;position:relative;top:-1px}
.bar{display:flex;gap:4px;width:283px;height:17px}
.cell{flex:1;border:2px solid #000}
.cell.f{background:#000}
.sv{flex:1;text-align:right;font-size:19px;line-height:1}
.breed{padding:13px 16px 15px 16px}
.bboxes{display:flex;gap:12px;margin-top:13px}
.bbox{flex:1;border:5px solid #000;border-radius:14px;padding:11px 6px 11px 6px;text-align:center;min-width:0}
.lbl{font-size:13px;letter-spacing:1px;line-height:1;white-space:nowrap}
.bv{font-family:VT;font-size:35px;line-height:1;margin-top:7px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.egg{font-family:VT;font-size:25px;line-height:28px;margin-top:7px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.info{display:flex;gap:12px;margin-top:16px;height:87px;flex:none}
.ibox{flex:1;background:#fff;border:5px solid #000;border-radius:14px;text-align:center;padding:11px 4px 0 4px;min-width:0}
.iv{font-family:VT;font-size:35px;line-height:1;margin-top:7px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.row2{display:flex;gap:16px;margin-top:16px;flex:none}
.evo{flex:1 1 auto;padding:13px 16px 17px 16px;min-width:0;overflow:hidden}
.learn{flex:0 0 auto;width:466px;padding:13px 16px 16px 16px}
.chain{display:flex;align-items:center;margin-top:13px}
.stage{flex:1;display:flex;flex-direction:column;gap:8px;align-items:stretch;min-width:0}
.stage.multi .node img{width:68px;height:68px}
.stage.grid{display:grid;grid-template-columns:repeat(2,1fr);gap:6px}
.stage.grid .node img{width:52px;height:52px}
.stage.grid .en{font-size:9px;letter-spacing:0}
.stage.grid .ec{font-size:15px}
.node{display:flex;flex-direction:column;align-items:center;min-width:0}
.node img{width:104px;height:104px;object-fit:contain;image-rendering:pixelated;filter:grayscale(1) contrast(1.12) brightness(1.12)}
.node img.art{image-rendering:auto;filter:grayscale(1) contrast(1.15)}
.en{font-size:11px;letter-spacing:0.5px;line-height:1;margin-top:3px;white-space:nowrap;max-width:100%%;overflow:hidden;text-overflow:ellipsis}
.en.cur{padding:4px 6px 3px 6px;background:#000;color:#fff;border-radius:4px}
.ec{font-family:VT;font-size:19px;line-height:1;margin-top:2px;white-space:nowrap;max-width:100%%;overflow:hidden;text-overflow:ellipsis}
.arrow{flex:none;width:30px;display:flex;justify-content:center;align-self:center;margin-bottom:18px;height:17px}
.noevo{font-family:VT;font-size:26px;line-height:1.2;margin-top:24px}
.moves{display:flex;gap:18px;margin-top:12px}
.mcol{flex:1;min-width:0;display:grid;grid-template-columns:46px minmax(0,1fr);column-gap:10px;row-gap:9px;align-content:start;align-items:baseline}
.ml{font-family:VT;font-size:22px;line-height:22px;white-space:nowrap}
.mn{font-size:11px;letter-spacing:1px;line-height:11px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0}
.row3{display:flex;gap:16px;margin-top:16px;flex:1;min-height:0}
.dexp{width:658px;flex:none;padding:13px 17px 11px 17px;display:flex;flex-direction:column}
.dext{flex:1;display:flex;align-items:center;font-family:VT;font-size:%(dx_fs)spx;line-height:1.18;overflow:hidden;margin-top:10px}
.match{flex:1;padding:13px 16px 14px 16px;overflow:hidden}
.sec{font-size:13px;letter-spacing:1px;line-height:1;margin-top:12px}
.ph+.sec{margin-top:11px}
.chips{display:flex;flex-wrap:wrap;gap:6px;margin-top:7px}
.chip{height:35px;border:3px solid #000;border-radius:6px;padding:0 9px;display:flex;align-items:center;white-space:nowrap}
.chip.w{background:#000;color:#fff}
.ct{font-size:11px;letter-spacing:0.8px;line-height:1}
.cm{font-family:VT;font-size:16px;line-height:1;margin-left:5px}
.none{font-family:VT;font-size:22px;line-height:1;margin-top:6px}
.foot{display:flex;justify-content:space-between;align-items:center;height:16px;margin-top:16px;flex:none}
.fl{font-size:13px;letter-spacing:1px;line-height:1;white-space:nowrap;padding-left:4px;max-width:760px;overflow:hidden;text-overflow:ellipsis}
.fr{font-size:14px;letter-spacing:1px;line-height:1;white-space:nowrap;display:flex;align-items:center;padding-right:3px}
.fdot{width:13px;height:13px;border-radius:50%%;background:#000;margin-right:16px;position:relative;top:1.5px}
"""

STAR_SVG = (
    '<svg width="15" height="14" viewBox="0 0 15 14"><polygon fill="#fff" '
    'points="7.5,0 9.3,5.2 15,5.3 10.4,8.6 12.1,14 7.5,10.8 2.9,14 4.6,8.6 0,5.3 5.7,5.2"/></svg>'
)
ARROW_SVG = '<svg width="14" height="17" viewBox="0 0 14 17"><polygon points="0,0 14,8.5 0,17" fill="#000"/></svg>'

_json_cache = {}
_chart_cache = None


def api(rel):
    if rel.startswith("http") or rel.startswith("/api/v2/"):
        idx = rel.find("/api/v2/")
        rel = rel[idx + len("/api/v2/"):] if idx >= 0 else rel
    rel = rel.strip("/")
    if rel in _json_cache:
        return _json_cache[rel]
    path = os.path.join(API_ROOT, rel, "index.json")
    with open(path, "r", encoding="utf-8") as f:
        data = json.load(f)
    _json_cache[rel] = data
    return data


def en(entries, key="name"):
    for item in entries or []:
        if (item.get("language") or {}).get("name") == "en":
            val = item.get(key)
            if val:
                return val
    return None


def ident_label(s):
    return (s or "").replace("-", " ").upper()


def fmt_num(x):
    return ("%.1f" % x).rstrip("0").rstrip(".")


def type_chart():
    global _chart_cache
    if _chart_cache is not None:
        return _chart_cache
    chart = {a: {d: 1.0 for d in TYPE_ORDER} for a in TYPE_ORDER}
    for tid in range(1, 19):
        t = api(f"type/{tid}")
        a = t["name"]
        if a not in chart:
            continue
        rel = t["damage_relations"]
        for key, mult in (("double_damage_to", 2.0), ("half_damage_to", 0.5), ("no_damage_to", 0.0)):
            for d in rel.get(key, []):
                if d["name"] in chart[a]:
                    chart[a][d["name"]] = mult
    _chart_cache = chart
    return chart


def matchup(types):
    chart = type_chart()
    weak, resist, immune = [], [], []
    for a in TYPE_ORDER:
        m = 1.0
        for d in types:
            if d in chart[a]:
                m *= chart[a][d]
        if m == 0:
            immune.append((a, m))
        elif m > 1:
            weak.append((a, m))
        elif m < 1:
            resist.append((a, m))
    order = {t: i for i, t in enumerate(TYPE_ORDER)}
    weak.sort(key=lambda x: (-x[1], order[x[0]]))
    resist.sort(key=lambda x: (x[1], order[x[0]]))
    immune.sort(key=lambda x: order[x[0]])
    return weak, resist, immune


def mult_label(m):
    return {4.0: "x4", 2.0: "x2", 0.5: "x½", 0.25: "x¼", 0.0: "x0"}[m]


def _id(url):
    return int(url.rstrip("/").split("/")[-1])


def condition_text(details):
    if not details:
        return ""
    d = details[0]
    trig = (d.get("trigger") or {}).get("name") or ""
    item = d.get("item")
    held = d.get("held_item")
    tod = d.get("time_of_day") or ""
    parts = []
    if trig == "level-up":
        if d.get("min_level"):
            parts.append("LV.%d" % d["min_level"])
        if d.get("min_happiness"):
            parts.append("FRIENDSHIP")
        if d.get("min_affection"):
            parts.append("AFFECTION")
        if d.get("min_beauty"):
            parts.append("BEAUTY")
        if held:
            parts.append("HOLD " + ident_label(held["name"]))
        if d.get("known_move"):
            parts.append("KNOWS " + ident_label(d["known_move"]["name"]))
        if d.get("known_move_type"):
            parts.append(ident_label(d["known_move_type"]["name"]) + " MOVE")
        if d.get("party_species"):
            parts.append("WITH " + ident_label(d["party_species"]["name"]))
        if d.get("location"):
            parts.append("LOCATION")
        if tod in ("day", "night", "dusk"):
            parts.append(tod.upper())
        if not parts:
            parts.append("LEVEL UP")
        return " ".join(parts)
    if trig == "trade":
        return "TRADE" + (" + " + ident_label(held["name"]) if held else "")
    if trig == "use-item" and item:
        return ident_label(item["name"])
    return ident_label(trig)


def evolution(species):
    ec_ref = species.get("evolution_chain")
    if not ec_ref or not ec_ref.get("url"):
        return []
    chain = api(ec_ref["url"])["chain"]
    me = species["id"]

    def node_id(n):
        return _id(n["species"]["url"])

    def find(n, path):
        path = path + [n]
        if node_id(n) == me:
            return path
        for c in n.get("evolves_to", []):
            r = find(c, path)
            if r:
                return r
        return None

    path = find(chain, [])
    if not path:
        return []
    me_node = path[-1]
    children = [c for c in me_node.get("evolves_to", []) if node_id(c) <= 1025]

    def mk(n, current=False, is_root=False):
        sid = node_id(n)
        cond = "" if is_root else condition_text(n.get("evolution_details"))
        return dict(id=sid, name=n["species"]["name"], cond=cond, current=current)

    stages = [[mk(n, current=(node_id(n) == me), is_root=(i == 0))] for i, n in enumerate(path)]
    if children:
        stages.append([mk(c) for c in children[:8]])
        if len(children) == 1:
            grand = [g for g in children[0].get("evolves_to", []) if node_id(g) <= 1025]
            if grand:
                stages.append([mk(g) for g in grand[:4]])
    if len(stages) == 1:
        return []
    return stages


def learnset(pokemon):
    by_vg = {}
    for m in pokemon.get("moves", []):
        for d in m.get("version_group_details", []):
            if (d.get("move_learn_method") or {}).get("name") == "level-up":
                vg = d["version_group"]["name"]
                by_vg.setdefault(vg, []).append((d["level_learned_at"], m["move"]))
    chosen_vg = None
    for vg in VG_PRIORITY:
        if by_vg.get(vg):
            chosen_vg = vg
            break
    if not chosen_vg and by_vg:
        chosen_vg = next(iter(by_vg.keys()))
    if not chosen_vg:
        return [], "LEVEL-UP"
    rows = by_vg[chosen_vg]
    rows.sort(key=lambda r: r[0])
    out = []
    seen = set()
    for lvl, mv in rows:
        if mv["name"] in seen:
            continue
        seen.add(mv["name"])
        try:
            name = en(api(mv["url"])["names"]) or ident_label(mv["name"])
        except Exception:
            name = ident_label(mv["name"])
        out.append(("—" if lvl <= 1 else "L%d" % lvl, name.upper()))
        if len(out) >= 10:
            break
    return out, VG_LABEL.get(chosen_vg, ident_label(chosen_vg))


def flavor(species):
    entries = [f for f in species.get("flavor_text_entries", []) if (f.get("language") or {}).get("name") == "en"]
    if not entries:
        return "No Pokédex entry recorded."
    # Prefer the most recent clean English entry that isn't super long.
    picked = entries[-1]
    for f in reversed(entries):
        t = f.get("flavor_text", "")
        if 40 <= len(t) <= 185:
            picked = f
            break
    t = picked.get("flavor_text", "")
    t = t.replace("\u00ad\n", "").replace("\u00ad\x0c", "").replace("\u00ad", "")
    t = re.sub(r"(?<=\w)-[\n\x0c\r]+(?=\w)", "-", t)
    t = re.sub(r"[\n\x0c\r]+", " ", t)
    t = re.sub(r" +", " ", t).strip()
    return t


def sprite_file(pid):
    px = os.path.join(SPRITES_ROOT, "pokemon", f"{pid}.png")
    if os.path.isfile(px):
        return "file://" + px, False
    art = os.path.join(SPRITES_ROOT, "pokemon", "other", "official-artwork", f"{pid}.png")
    if os.path.isfile(art):
        return "file://" + art, True
    return "", False


def display_name(species, pokemon_name):
    nm = en(species.get("names"), "name")
    if nm:
        return nm.upper()
    return ident_label(pokemon_name)


def build_entry(pid):
    p = api(f"pokemon/{pid}")
    s = api(f"pokemon-species/{pid}")
    types = [t["type"]["name"] for t in sorted(p["types"], key=lambda t: t["slot"])]
    weak, resist, immune = matchup(types)
    stats = {x["stat"]["name"]: x["base_stat"] for x in p["stats"]}
    evs = [(x["stat"]["name"], x["effort"]) for x in p["stats"] if x["effort"]]
    gr = s.get("gender_rate", -1)
    gender = "NONE" if gr is None or gr < 0 else fmt_num((8 - gr) / 8 * 100) + "% M"
    abilities = [a for a in sorted(p.get("abilities", []), key=lambda a: a["slot"]) if not a.get("is_hidden")]
    if not abilities:
        abilities = sorted(p.get("abilities", []), key=lambda a: a["slot"])[:1]
    ab_names = []
    for a in abilities:
        try:
            nm = en(api(a["ability"]["url"])["names"]) or ident_label(a["ability"]["name"])
        except Exception:
            nm = ident_label(a["ability"]["name"])
        ab_names.append(nm.upper())
    egg_groups = [ident_label(e["name"]) for e in s.get("egg_groups", [])]
    egg = " / ".join(egg_groups) if egg_groups else "-"
    hatch = "%d cyc" % s["hatch_counter"] if s.get("hatch_counter") is not None else "-"
    exp = str(p["base_experience"]) if p.get("base_experience") is not None else "-"
    catch = str(s["capture_rate"]) if s.get("capture_rate") is not None else "-"
    habitat = ident_label(s["habitat"]["name"]) if s.get("habitat") else "-"
    growth_raw = (s.get("growth_rate") or {}).get("name") or ""
    growth = GROWTH.get(growth_raw, ident_label(growth_raw) or "-")
    friendship = str(s["base_happiness"]) if s.get("base_happiness") is not None else "-"
    gen_name = (s.get("generation") or {}).get("name") or "generation-i"
    learn, learn_label = learnset(p)
    evo = evolution(s)
    # Build nice display names for evo nodes too
    for stage in evo:
        for nd in stage:
            try:
                sp_nd = api(f"pokemon-species/{nd['id']}")
                nd["display"] = display_name(sp_nd, nd["name"])
            except Exception:
                nd["display"] = ident_label(nd["name"])
    return dict(
        id=pid,
        slug=s["name"],
        name=display_name(s, p["name"]),
        genus=en(s.get("genera"), "genus") or "",
        gen_roman=GEN_ROMAN.get(gen_name, "I"),
        types=types,
        legendary=bool(s.get("is_legendary") or s.get("is_mythical")),
        mythical=bool(s.get("is_mythical")),
        stats=[(lbl, stats.get(k, 0)) for k, lbl in STAT_KEYS],
        total=sum(stats.get(k, 0) for k, _ in STAT_KEYS),
        ev=" ".join("%s +%d" % (EV_LABEL[k], v) for k, v in evs) or "-",
        egg=egg,
        hatch=hatch,
        gender=gender,
        ht=fmt_num(p["height"] / 10) + " m",
        wt=fmt_num(p["weight"] / 10) + " kg",
        exp=exp,
        catch=catch,
        habitat=habitat,
        growth=growth,
        friendship=friendship,
        evolution=evo,
        learn=learn,
        learn_label=learn_label,
        dex=flavor(s),
        weak=weak,
        resist=resist,
        immune=immune,
        ability=" / ".join(ab_names) or "-",
    )


def build_html(e):
    nlen = len(e["name"])
    nm_fs = 32 if nlen <= 13 else (26 if nlen <= 17 else 22)
    nm_ls = 2 if nlen <= 13 else 1
    dlen = len(e["dex"])
    dx_fs = 44 if dlen <= 135 else (38 if dlen <= 185 else 33)
    css = CSS % dict(fonts=FONTS_ROOT, nm_fs=nm_fs, nm_ls=nm_ls, dx_fs=dx_fs)
    esc = lambda s: html.escape(str(s), quote=True)
    o = [
        '<div class="ab dev"></div>',
        '<div class="ab lens"></div><div class="ab pupil"></div><div class="ab glint"></div>',
    ]
    for i, x in enumerate((168.5, 198.5, 228.5)):
        o.append('<div class="ab led%s" style="left:%spx"></div>' % (" on" if i == 0 else "", x))
    o.append('<div class="ab title">POKéDEX</div>')
    o.append('<div class="main">')

    # Top section
    no_str = "No.%04d" % e["id"] if e["id"] >= 1000 else "No.%03d" % e["id"]
    spr_src, is_art = sprite_file(e["id"])
    o.append('<div class="top"><div class="left"><div class="bezel"><div class="screen">')
    o.append('<div class="no">%s</div><div class="gen">GEN %s</div>' % (no_str, esc(e["gen_roman"])))
    if spr_src:
        o.append('<img class="spr%s" src="%s">' % (" art" if is_art else "", spr_src))
    o.append('<div class="nm">%s</div><div class="genus">%s</div>' % (esc(e["name"]), esc(e["genus"])))
    o.append('</div><div class="bdot"></div>')
    for x in (381, 434, 487, 540):
        o.append('<div class="dash" style="left:%dpx"></div>' % x)
    o.append('</div>')

    tag = "MYTHICAL" if e["mythical"] else "LEGENDARY"
    widths = [19 * len(t) + 40 for t in e["types"]] + ([19 * len(tag) + 40 + 38] if e["legendary"] else [])
    wrapped = e["legendary"] and sum(widths) + 12 * (len(widths) - 1) > 612
    o.append('<div class="badges%s%s">' % (" tall" if e["legendary"] else "", " wrapped" if wrapped else ""))
    for t in e["types"]:
        o.append('<div class="badge">%s</div>' % t.upper())
    if e["legendary"]:
        o.append('<div class="badge%s"><span class="star">%s</span><span class="bt">%s</span></div>' % (
            " wrap" if wrapped else "", STAR_SVG, tag))
    o.append('</div></div>')

    # Right column: base stats + breeding
    o.append('<div class="right">')
    o.append('<div class="pan stats"><div class="ph"><div class="pt">BASE STATS</div><div class="pr">TOTAL %d</div></div><div class="srows">' % e["total"])
    for lbl, v in e["stats"]:
        n = max(1, min(15, int(round(v / 11.25))))
        cells = "".join('<div class="cell%s"></div>' % (" f" if i < n else "") for i in range(15))
        o.append('<div class="srow"><div class="sl">%s</div><div class="bar">%s</div><div class="sv">%d</div></div>' % (lbl, cells, v))
    o.append('</div></div>')

    o.append('<div class="pan breed"><div class="ph"><div class="pt">BREEDING</div><div class="pr">EV %s</div></div>' % esc(e["ev"]))
    o.append('<div class="bboxes"><div class="bbox"><div class="lbl">EGG GROUP</div><div class="egg">%s</div></div>' % esc(e["egg"]))
    o.append('<div class="bbox"><div class="lbl">HATCH</div><div class="bv">%s</div></div>' % esc(e["hatch"]))
    o.append('<div class="bbox"><div class="lbl">GENDER</div><div class="bv">%s</div></div></div></div>' % esc(e["gender"]))
    o.append('</div></div>')

    # Info row
    o.append('<div class="info">')
    for lbl, key in (("HT", "ht"), ("WT", "wt"), ("EXP", "exp"), ("CATCH", "catch"), ("HABITAT", "habitat"), ("GROWTH", "growth"), ("FRIENDSHIP", "friendship")):
        o.append('<div class="ibox"><div class="lbl">%s</div><div class="iv">%s</div></div>' % (lbl, esc(e[key])))
    o.append('</div>')

    # Evolution + learnset
    o.append('<div class="row2"><div class="pan evo"><div class="pt">EVOLUTION</div>')
    if not e["evolution"]:
        o.append('<div class="noevo">This Pokémon does not evolve.</div>')
    else:
        o.append('<div class="chain">')
        for si, stage in enumerate(e["evolution"]):
            if si:
                o.append('<div class="arrow">%s</div>' % ARROW_SVG)
            cls = " grid" if len(stage) >= 4 else (" multi" if len(stage) > 1 else "")
            o.append('<div class="stage%s">' % cls)
            for nd in stage:
                nsrc, nart = sprite_file(nd["id"])
                img_tag = '<img class="%s" src="%s">' % ("art" if nart else "", nsrc) if nsrc else ""
                cond_tag = '<div class="ec">%s</div>' % esc(nd["cond"]) if nd["cond"] else ""
                o.append('<div class="node">%s<div class="en%s">%s</div>%s</div>' % (
                    img_tag, " cur" if nd["current"] else "", esc(nd["display"]), cond_tag))
            o.append('</div>')
        o.append('</div>')
    o.append('</div>')

    o.append('<div class="pan learn"><div class="ph"><div class="pt">LEARNSET</div><div class="pr">%s</div></div>' % esc(e["learn_label"]))
    mv = e["learn"]
    if not mv:
        o.append('<div class="noevo">No level-up moves recorded.</div>')
    else:
        rows = max(1, (len(mv) + 1) // 2)
        o.append('<div class="moves">')
        for col in (mv[:rows], mv[rows:]):
            o.append('<div class="mcol">')
            for lv, name in col:
                o.append('<div class="ml">%s</div><div class="mn">%s</div>' % (esc(lv), esc(name)))
            o.append('</div>')
        o.append('</div>')
    o.append('</div></div>')

    # Dex + matchup
    o.append('<div class="row3"><div class="pan dexp"><div class="pt">DEX ENTRY</div><div class="dext"><div>%s</div></div></div>' % esc(e["dex"]))
    o.append('<div class="pan match"><div class="ph"><div class="pt">MATCHUP</div><div class="pr">%s</div></div>' % "/".join(t.upper() for t in e["types"]))
    for title, items, cls in (("WEAK TO", e["weak"], "w"), ("RESISTS", e["resist"], "r"), ("IMMUNE", e["immune"], "i")):
        if cls == "i" and not items:
            continue
        o.append('<div class="sec">%s</div>' % title)
        if items:
            o.append('<div class="chips">' + "".join(
                '<div class="chip %s"><span class="ct">%s</span><span class="cm">%s</span></div>' % (cls, t.upper(), mult_label(m))
                for t, m in items
            ) + '</div>')
        else:
            o.append('<div class="none">none</div>')
    o.append('</div></div>')

    # Footer
    o.append('<div class="foot"><div class="fl">ABILITY: %s</div><div class="fr"><span class="fdot"></span>RANDOM ENCOUNTER</div></div>' % esc(e["ability"]))
    o.append('</div>')
    return "<!DOCTYPE html><html><head><meta charset='utf-8'><style>%s</style></head><body>%s</body></html>" % (css, "\n".join(o))


def to_16_level_greyscale_png(png_bytes):
    """Quantize to Kindle's 16-level greyscale palette (4-bit PNG) for crisp e-ink display & tiny file size."""
    im = Image.open(io.BytesIO(png_bytes)).convert("L")
    # Snap each pixel to nearest 16-level e-ink shade (0..15) and store as 4-bit paletted PNG.
    idx = im.point(lambda p: (p + 8) // 17, mode="L")
    pal_im = idx.convert("P")
    palette = []
    for i in range(16):
        g = i * 17
        palette.extend((g, g, g))
    palette.extend((0, 0, 0) * (256 - 16))
    pal_im.putpalette(palette)
    buf = io.BytesIO()
    pal_im.save(buf, format="PNG", optimize=True, bits=4)
    return buf.getvalue()


def worker_render(args):
    worker_id, pids, out_dir = args
    tmp_html = os.path.join(SCRATCH, "tmp", f"worker_{worker_id}.html")
    os.makedirs(os.path.dirname(tmp_html), exist_ok=True)
    pw = sync_playwright().start()
    launch_kw = {"args": ["--font-render-hinting=none", "--disable-lcd-text", "--no-sandbox"]}
    if os.path.isfile("/usr/bin/google-chrome"):
        launch_kw["executable_path"] = "/usr/bin/google-chrome"
    browser = pw.chromium.launch(**launch_kw)
    ctx = browser.new_context(viewport={"width": W, "height": H}, device_scale_factor=1)
    page = ctx.new_page()
    done = 0
    total_bytes = 0
    try:
        for pid in pids:
            e = build_entry(pid)
            out_path = os.path.join(out_dir, f"{pid:04d}-{e['slug']}.png")
            if os.path.isfile(out_path) and os.path.getsize(out_path) > 1000:
                done += 1
                total_bytes += os.path.getsize(out_path)
                continue
            html_str = build_html(e)
            with open(tmp_html, "w", encoding="utf-8") as f:
                f.write(html_str)
            page.goto("file://" + tmp_html)
            page.evaluate("document.fonts.ready")
            page.evaluate("() => Promise.all(Array.from(document.images).map(i => i.complete ? 0 : new Promise(r => { i.onload = i.onerror = r; })))")
            raw_png = page.screenshot(clip={"x": 0, "y": 0, "width": W, "height": H}, type="png")
            small_png = to_16_level_greyscale_png(raw_png)
            with open(out_path, "wb") as f:
                f.write(small_png)
            done += 1
            total_bytes += len(small_png)
            if done % 50 == 0:
                print(f"[w{worker_id}] {done}/{len(pids)} rendered (avg {total_bytes // done // 1024} KB)", flush=True)
    finally:
        browser.close()
        pw.stop()
    return done, total_bytes


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ids", default="1-1025", help="Range like 1-1025 or comma list like 1,133,1025")
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--out-dir", default=os.path.join(SCRATCH, "out-1025"))
    ap.add_argument("--zip-out", default=os.path.join(SCRATCH, "pokedex-all-1025-kindle-pw5.zip"))
    args = ap.parse_args()

    pids = []
    for part in args.ids.split(","):
        if "-" in part:
            a, b = map(int, part.split("-"))
            pids.extend(range(a, b + 1))
        else:
            pids.append(int(part))
    os.makedirs(args.out_dir, exist_ok=True)
    t0 = time.time()
    n_workers = min(args.workers, len(pids))
    chunks = [pids[i::n_workers] for i in range(n_workers)]
    with mp.Pool(n_workers) as pool:
        results = pool.map(worker_render, [(i, c, args.out_dir) for i, c in enumerate(chunks)])
    tot = sum(r[0] for r in results)
    tot_b = sum(r[1] for r in results)
    print(f"Rendered {tot} plates in {time.time() - t0:.1f}s, total PNG bytes = {tot_b / (1024*1024):.2f} MB", flush=True)

    if args.zip_out and len(pids) >= 1000:
        files = sorted(f for f in os.listdir(args.out_dir) if f.endswith(".png"))
        with zipfile.ZipFile(args.zip_out, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
            for fn in files:
                zf.write(os.path.join(args.out_dir, fn), arcname=fn)
        zmb = os.path.getsize(args.zip_out) / (1024 * 1024)
        print(f"Wrote {args.zip_out} ({len(files)} PNGs, {zmb:.2f} MB)", flush=True)


if __name__ == "__main__":
    main()
