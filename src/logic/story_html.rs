//! `lox config diff`: the explained diff as one self-contained page.
//!
//! "What changed": a card per story, each input it touches drawn before and
//! after as a small circuit (`story_svg`), with the change in one line.
//! "On the pages": every logic page the change touches, drawn at the real
//! block positions: added blocks and wires green, removed ones red and
//! dashed, blocks with changed settings amber. Picking a story lights up its
//! blocks and wires and zooms to them; the drawing pans and zooms.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use super::story::{Explained, render};
use super::story_svg;
use super::{DiffLine, Logic, param_text};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Same,
    Added,
    Removed,
    Changed,
}

impl Status {
    fn class(self) -> &'static str {
        match self {
            Status::Same => "same",
            Status::Added => "add",
            Status::Removed => "del",
            Status::Changed => "chg",
        }
    }
}

/// Where a block's connectors sit: inputs down the left edge, outputs down
/// the right, in document order.
fn anchors(
    l: &Logic,
    uuid: &str,
    ins: &BTreeSet<String>,
    outs: &BTreeSet<String>,
) -> HashMap<String, (f64, f64)> {
    let mut m = HashMap::new();
    let Some(b) = l.blocks.get(uuid) else {
        return m;
    };
    let Some([x1, y1, x2, y2]) = b.rect else {
        return m;
    };
    let ports = l.ports.get(uuid).cloned().unwrap_or_default();
    let left: Vec<&String> = ports
        .iter()
        .map(|(_, p)| p)
        .filter(|p| ins.contains(*p))
        .collect();
    let right: Vec<&String> = ports
        .iter()
        .map(|(_, p)| p)
        .filter(|p| outs.contains(*p))
        .collect();
    let h = (y2 - y1) as f64;
    for (side, x, list) in [(0, x1, &left), (1, x2, &right)] {
        let n = list.len() as f64;
        for (i, p) in list.iter().enumerate() {
            let y = y1 as f64 + h * (i as f64 + 1.0) / (n + 1.0);
            let _ = side;
            m.insert((*p).clone(), (x as f64, y));
        }
    }
    m
}

struct Wire {
    from: String,
    to: String,
    inv: bool,
    status: Status,
}

/// Raw wires between blocks of `page`, old and new side by side.
fn page_wires(a: &Logic, b: &Logic, page: &str) -> Vec<Wire> {
    let on_page = |l: &Logic, port: &str| {
        l.port_owner
            .get(port)
            .and_then(|(o, _)| l.blocks.get(o))
            .is_some_and(|bl| bl.page.as_deref() == Some(page) && bl.rect.is_some())
    };
    let set = |l: &Logic| -> BTreeMap<(String, String), bool> {
        l.raw_wires
            .iter()
            .filter(|(s, d)| on_page(l, s) && on_page(l, d))
            .map(|(s, d)| ((s.clone(), d.clone()), l.inverted.contains(d)))
            .collect()
    };
    let (wa, wb) = (set(a), set(b));
    let mut out = Vec::new();
    for ((s, d), inv) in &wb {
        let status = match wa.get(&(s.clone(), d.clone())) {
            None => Status::Added,
            Some(i) if i != inv => Status::Changed,
            Some(_) => Status::Same,
        };
        out.push(Wire {
            from: s.clone(),
            to: d.clone(),
            inv: *inv,
            status,
        });
    }
    for ((s, d), inv) in &wa {
        if !wb.contains_key(&(s.clone(), d.clone())) {
            out.push(Wire {
                from: s.clone(),
                to: d.clone(),
                inv: *inv,
                status: Status::Removed,
            });
        }
    }
    out
}

/// The explained diff as an HTML page.
pub fn html(
    a: &Logic,
    b: &Logic,
    x: &Explained,
    lines: &[DiffLine],
    old: &str,
    new: &str,
) -> String {
    // block status
    let mut status: HashMap<String, Status> = HashMap::new();
    for u in b.blocks.keys() {
        let s = match a.blocks.get(u) {
            None => Status::Added,
            Some(o) if o.params != b.blocks[u].params => Status::Changed,
            Some(_) => Status::Same,
        };
        status.insert(u.clone(), s);
    }
    for u in a.blocks.keys() {
        if !b.blocks.contains_key(u) {
            status.insert(u.clone(), Status::Removed);
        }
    }
    // story membership
    let mut stories_of: HashMap<String, Vec<usize>> = HashMap::new();
    for s in &x.stories {
        for u in &s.blocks {
            stories_of.entry(u.clone()).or_default().push(s.number);
        }
    }
    // pages with changes, in document order
    let mut pages: Vec<String> = Vec::new();
    let mut wires_by_page: HashMap<String, Vec<Wire>> = HashMap::new();
    for title in b.page_titles.iter().chain(a.page_titles.iter()) {
        if pages.contains(title) || wires_by_page.contains_key(title) {
            continue;
        }
        let ws = page_wires(a, b, title);
        let block_change = status.iter().any(|(u, s)| {
            *s != Status::Same
                && [b, a]
                    .iter()
                    .find_map(|l| l.blocks.get(u))
                    .is_some_and(|bl| bl.page.as_deref() == Some(title) && bl.rect.is_some())
        });
        if block_change || ws.iter().any(|w| w.status != Status::Same) {
            pages.push(title.clone());
        }
        wires_by_page.insert(title.clone(), ws);
    }

    let mut svgs = String::new();
    for (pi, page) in pages.iter().enumerate() {
        let ws = &wires_by_page[page];
        // ports in use, per side
        let mut ins = BTreeSet::new();
        let mut outs = BTreeSet::new();
        for w in ws {
            outs.insert(w.from.clone());
            ins.insert(w.to.clone());
        }
        // blocks on the page: new side, plus removed ones from the old side
        let mut drawn: Vec<(&Logic, String)> = Vec::new();
        for l in [b, a] {
            for u in &l.order {
                let bl = &l.blocks[u];
                if bl.page.as_deref() != Some(page) || bl.rect.is_none() {
                    continue;
                }
                if std::ptr::eq(l, a) && b.blocks.contains_key(u) {
                    continue;
                }
                drawn.push((l, u.clone()));
            }
        }
        let mut pos: HashMap<(bool, String), (f64, f64)> = HashMap::new();
        for (l, u) in &drawn {
            for (p, xy) in anchors(l, u, &ins, &outs) {
                pos.insert((std::ptr::eq(*l, a), p), xy);
            }
        }
        // removed wires into kept blocks end where the block is drawn now;
        // only a connector the new side lost keeps its old place
        for u in a.blocks.keys().filter(|u| b.blocks.contains_key(*u)) {
            for l in [b, a] {
                for (p, xy) in anchors(l, u, &ins, &outs) {
                    pos.entry((true, p)).or_insert(xy);
                }
            }
        }
        let (mut minx, mut miny, mut maxx, mut maxy) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for (l, u) in &drawn {
            let [x1, y1, x2, y2] = l.blocks[u].rect.unwrap();
            minx = minx.min(x1);
            miny = miny.min(y1);
            maxx = maxx.max(x2);
            maxy = maxy.max(y2);
        }
        if minx == i64::MAX {
            continue;
        }
        let pad = 600;
        let _ = write!(
            svgs,
            r#"<section class="page" data-page="{pi}"><h2>{}</h2><svg class="canvas" viewBox="{} {} {} {}" data-full="{} {} {} {}" xmlns="http://www.w3.org/2000/svg">"#,
            esc(page),
            minx - pad,
            miny - pad,
            maxx - minx + 2 * pad,
            maxy - miny + 2 * pad,
            minx - pad,
            miny - pad,
            maxx - minx + 2 * pad,
            maxy - miny + 2 * pad
        );
        svgs.push_str(r#"<g class="wires">"#);
        // unchanged wires first, so changes draw on top
        let mut order: Vec<&Wire> = ws.iter().collect();
        order.sort_by_key(|w| w.status != Status::Same);
        for w in order {
            let old_side = w.status == Status::Removed;
            let (Some(&(x1, y1)), Some(&(x2, y2))) = (
                pos.get(&(old_side, w.from.clone())),
                pos.get(&(old_side, w.to.clone())),
            ) else {
                continue;
            };
            let l = if old_side { a } else { b };
            let ends: Vec<&String> = [&w.from, &w.to]
                .iter()
                .filter_map(|p| l.port_owner.get(*p).map(|(o, _)| o))
                .collect();
            let st: BTreeSet<usize> = if w.status == Status::Same {
                BTreeSet::new()
            } else {
                ends.iter()
                    .flat_map(|o| stories_of.get(*o).cloned().unwrap_or_default())
                    .collect()
            };
            let xm = if x2 > x1 + 400.0 {
                (x1 + x2) / 2.0
            } else {
                x1 + 300.0
            };
            let d = if x2 > x1 + 400.0 {
                format!("M{x1:.0} {y1:.0}H{xm:.0}V{y2:.0}H{x2:.0}")
            } else {
                // backwards: out, around, in
                let (yb, xb) = ((y1 + y2) / 2.0, x2 - 300.0);
                format!("M{x1:.0} {y1:.0}H{xm:.0}V{yb:.0}H{xb:.0}V{y2:.0}H{x2:.0}")
            };
            let tip = format!(
                "{} → {}{}",
                l.port_label(&w.from),
                if w.inv { "NOT " } else { "" },
                l.port_label(&w.to)
            );
            let _ = write!(
                svgs,
                r#"<g class="w {}" data-s="{}" data-a="{}" data-z="{}"><title>{}</title><path d="{d}"/>"#,
                w.status.class(),
                st.iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
                esc(ends.first().map(|s| s.as_str()).unwrap_or("")),
                esc(ends.get(1).map(|s| s.as_str()).unwrap_or("")),
                esc(&tip)
            );
            if w.inv {
                let _ = write!(
                    svgs,
                    r#"<circle class="inv" cx="{:.0}" cy="{y2:.0}" r="80"/>"#,
                    x2 - 80.0
                );
            }
            svgs.push_str("</g>");
        }
        svgs.push_str(r#"</g><g class="blocks">"#);
        for (l, u) in &drawn {
            let bl = &l.blocks[u];
            let [x1, y1, x2, y2] = bl.rect.unwrap();
            let s = status[u];
            let st = stories_of.get(u).cloned().unwrap_or_default();
            let params: Vec<String> = bl
                .shown_params(false)
                .map(|p| format!("{} {}", p.key, param_text(&bl.typ, &p.key, &p.value)))
                .collect();
            let mut tip = format!("{} ({})", bl.title, bl.typ);
            if !params.is_empty() {
                tip.push_str(&format!("\n{}", params.join(" · ")));
            }
            if s == Status::Changed
                && let Some(o) = a.blocks.get(u)
            {
                for p in &bl.params {
                    let was = o
                        .params
                        .iter()
                        .find(|q| q.key == p.key)
                        .map(|q| q.value.as_str());
                    if was != Some(p.value.as_str()) {
                        tip.push_str(&format!(
                            "\n{}: {} → {}",
                            p.key,
                            was.unwrap_or("—"),
                            p.value
                        ));
                    }
                }
            }
            let (w, h) = (x2 - x1, (y2 - y1).max(160));
            let _ = write!(
                svgs,
                r#"<g class="b {} {}" data-s="{}" data-u="{}"><title>{}</title><rect x="{x1}" y="{y1}" width="{w}" height="{h}" rx="40"/>"#,
                s.class(),
                if bl.is_ref() { "ref" } else { "fn" },
                st.iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
                esc(u),
                esc(&tip)
            );
            let fs = if h < 300 { 120 } else { 150 };
            let _ = write!(
                svgs,
                r#"<text x="{}" y="{}" font-size="{fs}">{}</text>"#,
                x1 + 60,
                y1 + fs + 20,
                esc(&bl.title)
            );
            if h >= 500 {
                let _ = write!(
                    svgs,
                    r#"<text class="ty" x="{}" y="{}" font-size="110">{}</text>"#,
                    x1 + 60,
                    y1 + fs + 160,
                    esc(&bl.typ)
                );
                for (i, p) in params
                    .iter()
                    .take(((h - 360) / 130).max(0) as usize)
                    .enumerate()
                {
                    let _ = write!(
                        svgs,
                        r#"<text class="pa" x="{}" y="{}" font-size="100">{}</text>"#,
                        x1 + 60,
                        y1 + fs + 290 + 130 * i as i64,
                        esc(p)
                    );
                }
            }
            svgs.push_str("</g>");
        }
        svgs.push_str("</g></svg></section>");
    }

    // the stories, each input drawn before and after
    let mut cards = String::new();
    let summary = lines
        .first()
        .map(|l| l.text.trim_start_matches("= ").to_string())
        .unwrap_or_default();
    let mut picker = String::new();
    for s in &x.stories {
        let names: Vec<String> = s
            .adds
            .iter()
            .map(|t| format!(r#"<span class="tag add">✚ {}</span>"#, esc(t)))
            .chain(
                s.removes
                    .iter()
                    .map(|t| format!(r#"<span class="tag del">✖ {}</span>"#, esc(t))),
            )
            .collect();
        let _ = write!(
            picker,
            r#"<button class="pick" data-n="{n}"><span class="n">{n}</span>{}</button>"#,
            names.join(" "),
            n = s.number
        );
        let _ = write!(
            cards,
            r#"<article class="story" id="story-{n}" data-n="{n}"><header><span class="n">{n}</span><div class="tags">{}</div><button class="goto" data-n="{n}">Show on the page →</button></header>"#,
            names.join(" "),
            n = s.number
        );
        for e in &s.effects {
            let _ = write!(
                cards,
                r#"<section class="effect"><h3><span class="arrow">▸</span> {}"#,
                esc(&e.target)
            );
            if let Some(p) = &e.page {
                let _ = write!(cards, r#" <span class="pg">{}</span>"#, esc(p));
            }
            cards.push_str("</h3>");
            if let Some(h) = &e.summary {
                let _ = write!(cards, r#"<p class="sum">{}</p>"#, esc(h));
            }
            cards.push_str(r#"<div class="ba">"#);
            for (label, ex, mark, side, class) in [
                ("Before", &e.before, "✖", story_svg::Side::Before, "bf"),
                ("After", &e.after, "✚", story_svg::Side::After, "af"),
            ] {
                let label = match (ex, side) {
                    (None, story_svg::Side::Before) => "Before: not wired",
                    (None, story_svg::Side::After) => "After: not wired",
                    _ => label,
                };
                let _ = write!(
                    cards,
                    r#"<figure class="{class}"><figcaption>{label}</figcaption>"#
                );
                match ex {
                    Some(ex) => {
                        cards.push_str(&story_svg::diagram(ex, &e.target, side, s.number));
                        let _ = write!(
                            cards,
                            r#"<pre class="formula">{}</pre>"#,
                            esc(&render(ex, mark, s.number).join("\n"))
                        );
                    }
                    None => cards.push_str(r#"<div class="empty">—</div>"#),
                }
                cards.push_str("</figure>");
            }
            cards.push_str("</div></section>");
        }
        cards.push_str("</article>");
    }
    if !x.settings.is_empty() {
        cards.push_str(r#"<article class="settings"><header><b>Settings</b></header><ul>"#);
        for s in &x.settings {
            let _ = write!(cards, "<li>{}</li>", esc(s));
        }
        cards.push_str("</ul></article>");
    }
    cards.push_str(r#"<details class="all"><summary>Every change, page by page</summary><pre class="details">"#);
    for l in lines.iter().skip(1) {
        let t = l
            .text
            .strip_prefix("# ")
            .map(|p| format!("\n{p}"))
            .unwrap_or_else(|| format!("  {}", l.text));
        cards.push_str(&esc(&t));
        cards.push('\n');
    }
    cards.push_str("</pre></details>");

    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Logic diff · {title}</title><style>{CSS}</style></head><body>
<header class="top"><div class="ttl"><b>Logic diff</b><span class="files">{old} → {new}</span></div><div class="sum-line">{summary}</div>
<nav><button class="tab on" data-tab="stories">What changed</button><button class="tab" data-tab="pages">On the pages</button></nav></header>
<main id="stories" class="view on"><div class="cards">{cards}</div></main>
<main id="pages-view" class="view"><aside class="picker"><div class="legend"><span class="k add">added</span><span class="k del">removed</span><span class="k chg">settings changed</span><span class="k same">unchanged</span><span class="k inv">inverted input</span></div><div class="row"><button id="all">Whole page</button><button id="fade">Fade unchanged</button></div>{picker}</aside><div id="pages">{svgs}</div></main>
<script>{JS}</script></body></html>"#,
        title = esc(new),
        old = esc(old),
        new = esc(new),
        summary = esc(&summary),
    )
}

const CSS: &str = r#"
:root{--add:#2b8a3e;--add-bg:#e6f6ea;--del:#c92a2a;--del-bg:#fdecec;--chg:#e67700;--chg-bg:#fff4d6;--ink:#1d2433;--mute:#7b8494;--line:#c9d0da;--bg:#f3f4f7;--card:#fff;--soft:#f8f9fb;--sig:#eef1f5;--accent:#3b5bdb;--accent-bg:#edf2ff;--edge:#8f98a8}
@media (prefers-color-scheme:dark){:root{--add:#69db7c;--add-bg:#1f3326;--del:#ff8787;--del-bg:#3b2224;--chg:#ffc078;--chg-bg:#3a2e1a;--ink:#e6e9ef;--mute:#9aa3b2;--line:#3a4150;--bg:#14171d;--card:#1c2028;--soft:#232833;--sig:#2a303c;--accent:#91a7ff;--accent-bg:#252c46;--edge:#7d8696}}
*{box-sizing:border-box}html,body{height:100%}
body{margin:0;font:14px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",Inter,sans-serif;color:var(--ink);background:var(--bg);display:flex;flex-direction:column}
header.top{display:flex;align-items:center;gap:22px;flex-wrap:wrap;padding:12px 24px;background:var(--card);border-bottom:1px solid var(--line)}
.ttl b{font-size:16px}.files{color:var(--mute);margin-left:10px}.sum-line{font-weight:600}
nav{margin-left:auto;display:flex;background:var(--soft);border:1px solid var(--line);border-radius:10px;padding:3px}
button{font:inherit;font-size:13px;color:var(--ink);padding:5px 12px;border:1px solid var(--line);border-radius:8px;background:var(--card);cursor:pointer}
nav .tab{border:0;background:none;color:var(--mute)}nav .tab.on{background:var(--card);color:var(--ink);box-shadow:0 1px 3px rgba(0,0,0,.12);font-weight:600}
.view{display:none;flex:1;min-height:0}.view.on{display:flex}
#stories{overflow:auto}.cards{width:100%;max-width:1280px;margin:0 auto;padding:24px;display:flex;flex-direction:column;gap:18px}
.story,.settings{background:var(--card);border:1px solid var(--line);border-radius:14px;padding:18px 22px;box-shadow:0 1px 2px rgba(0,0,0,.04)}
.story>header,.settings>header{display:flex;align-items:center;gap:12px;margin-bottom:4px}
.tags{display:flex;flex-wrap:wrap;gap:6px}.goto{margin-left:auto;white-space:nowrap}
.n{display:inline-grid;place-items:center;min-width:28px;height:28px;border-radius:50%;background:var(--ink);color:var(--card);font-weight:700;font-size:13px}
.tag{font-weight:600;font-size:12px;padding:2px 9px;border-radius:12px}.tag.add{background:var(--add-bg);color:var(--add)}.tag.del{background:var(--del-bg);color:var(--del)}
.effect{border-top:1px solid var(--line);margin-top:14px;padding-top:14px}
.effect h3{margin:0;font-size:15px}.arrow{color:var(--mute)}.pg{font-weight:400;font-size:12px;color:var(--mute);margin-left:6px}
.sum{display:inline-block;margin:8px 0 2px;padding:5px 12px;border-radius:8px;background:var(--accent-bg);color:var(--accent);font-weight:600}
.sum:before{content:"⇒ "}
.ba{display:flex;flex-wrap:wrap;gap:14px;margin-top:12px}
figure{margin:0;flex:1 1 auto;min-width:280px;max-width:100%;background:var(--soft);border:1px solid var(--line);border-radius:10px;padding:10px 14px 12px;overflow-x:auto}
figcaption{font-size:11px;font-weight:700;letter-spacing:.06em;text-transform:uppercase;margin-bottom:8px}.bf figcaption{color:var(--del)}.af figcaption{color:var(--add)}
.empty{color:var(--mute);padding:12px 0}
svg.dg{display:block;height:auto;font-family:inherit}
.dn rect,.dn path{fill:var(--card);stroke:var(--edge);stroke-width:1.2}
.dn text{fill:var(--ink)}.dn.sig rect{fill:var(--sig);stroke:transparent}.dn.none rect{fill:none;stroke-dasharray:3 3}.dn.none text{fill:var(--mute);font-style:italic}
.dn.target rect{fill:var(--ink);stroke:none}.dn.target text{fill:var(--card);font-weight:700}
.dn.add rect,.dn.add path{fill:var(--add-bg);stroke:var(--add);stroke-width:2}.dn.del rect,.dn.del path{fill:var(--del-bg);stroke:var(--del);stroke-width:2;stroke-dasharray:5 3}
.dn.ref rect{stroke-dasharray:4 3;fill:none}.dn.ref.add text{fill:var(--add)}.dn.ref.del text{fill:var(--del)}
.dn.wired rect{fill:var(--soft);stroke-dasharray:2 2}
.gate .sym{font-weight:800;font-size:16px;text-anchor:middle}.gate .sym.small{font-size:10px;letter-spacing:.05em}
.box .ty{fill:var(--mute);font-size:12px}.box .pa{font-size:12px}
.dcap{font-size:12px;font-weight:700;fill:var(--mute);paint-order:stroke;stroke:var(--soft);stroke-width:5px;stroke-linejoin:round}.dcap.add{fill:var(--add)}.dcap.del{fill:var(--del)}
.de{fill:none;stroke:var(--edge);stroke-width:1.6}.dneg{fill:var(--card);stroke:var(--ink);stroke-width:1.6}
.dpin{font-size:10px;font-weight:700;fill:var(--mute)}
pre{margin:0;font:12px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace;white-space:pre;overflow-x:auto}
.formula{display:none;margin-top:10px;color:var(--mute)}body.formulas .formula{display:block}
.settings ul{margin:6px 0 0;padding-left:20px}.all{margin:0 4px}.all summary{cursor:pointer;color:var(--mute)}.details{margin-top:8px;color:var(--mute)}
#pages-view .picker{width:290px;flex:none;overflow:auto;padding:16px;border-right:1px solid var(--line);background:var(--card);display:flex;flex-direction:column;gap:8px}
.legend{display:flex;flex-wrap:wrap;gap:6px 12px}.k{display:inline-flex;align-items:center;gap:6px;color:var(--mute);font-size:12px}
.k:before{content:"";width:14px;height:10px;border-radius:3px;border:2px solid}.k.add:before{border-color:var(--add);background:var(--add-bg)}.k.del:before{border-color:var(--del);background:var(--del-bg);border-style:dashed}
.k.chg:before{border-color:var(--chg);background:var(--chg-bg)}.k.same:before{border-color:var(--line);background:var(--card)}.k.inv:before{border-radius:50%;width:10px;border-color:var(--ink);background:var(--card)}
.row{display:flex;gap:6px;margin:4px 0 6px}.row button.on{background:var(--ink);color:var(--card)}
.pick{display:flex;flex-wrap:wrap;align-items:center;gap:6px;text-align:left;padding:8px 10px}.pick.sel{border-color:var(--ink);box-shadow:0 0 0 2px var(--ink) inset}
#pages{flex:1;overflow:auto;padding:16px;display:flex;flex-direction:column;gap:16px}
.page{background:var(--card);border:1px solid var(--line);border-radius:12px;display:flex;flex-direction:column;min-height:80vh}.page h2{font-size:14px;margin:0;padding:9px 14px;border-bottom:1px solid var(--line)}
.canvas{flex:1;width:100%;cursor:grab;user-select:none}.canvas:active{cursor:grabbing}
.w path,.w .inv,.b rect{vector-effect:non-scaling-stroke}
.w path{fill:none;stroke:var(--line);stroke-width:1px}.w.add path{stroke:var(--add);stroke-width:2.5px}.w.del path{stroke:var(--del);stroke-width:2px;stroke-dasharray:6 4}.w.chg path{stroke:var(--chg);stroke-width:2.5px}
.w .inv{fill:var(--card);stroke:var(--ink);stroke-width:1.5px}.w:hover path{stroke-width:4px}
.b rect{fill:var(--card);stroke:var(--edge);stroke-width:1px}.b.ref rect{fill:var(--soft)}.b text{fill:var(--ink);pointer-events:none}.b .ty{fill:var(--mute)}.b .pa{fill:var(--mute)}
.b.add rect{fill:var(--add-bg);stroke:var(--add);stroke-width:2.5px}.b.del rect{fill:var(--del-bg);stroke:var(--del);stroke-width:2px;stroke-dasharray:6 4}.b.del text{fill:var(--del);text-decoration:line-through}.b.chg rect{fill:var(--chg-bg);stroke:var(--chg);stroke-width:2.5px}
body.fade .b.same,body.fade .w.same{opacity:.25}
svg.focus .b,svg.focus .w{opacity:.12;transition:opacity .2s}svg.focus .hi{opacity:1}
.story:target{box-shadow:0 0 0 2px var(--accent)}
"#;

const JS: &str = r#"
const svgs=[...document.querySelectorAll('svg.canvas')];
const vb=s=>s.getAttribute('viewBox').split(' ').map(Number);
const setVb=(s,v)=>s.setAttribute('viewBox',v.map(n=>Math.round(n)).join(' '));
function fit(s,els){if(!els.length)return false;let x1=1e12,y1=1e12,x2=-1e12,y2=-1e12;
 for(const e of els){const b=e.getBBox();x1=Math.min(x1,b.x);y1=Math.min(y1,b.y);x2=Math.max(x2,b.x+b.width);y2=Math.max(y2,b.y+b.height);}
 const p=Math.max(500,(x2-x1)*.06);setVb(s,[x1-p,y1-p,x2-x1+2*p,y2-y1+2*p]);return true;}
const changed=s=>[...s.querySelectorAll('.b:not(.same),.w:not(.same)')];
let fitted=false;
function show(tab){document.querySelectorAll('.tab').forEach(t=>t.classList.toggle('on',t.dataset.tab===tab));
 document.getElementById('stories').classList.toggle('on',tab==='stories');
 document.getElementById('pages-view').classList.toggle('on',tab==='pages');
 if(tab==='pages'&&!fitted){fitted=true;for(const s of svgs)fit(s,changed(s));}}
document.querySelectorAll('.tab').forEach(t=>t.addEventListener('click',()=>show(t.dataset.tab)));
for(const s of svgs){
 s.addEventListener('wheel',ev=>{ev.preventDefault();const [x,y,w,h]=vb(s);const r=s.getBoundingClientRect();
  const f=Math.exp(ev.deltaY*0.0015);const px=x+(ev.clientX-r.left)/r.width*w,py=y+(ev.clientY-r.top)/r.height*h;
  setVb(s,[px-(px-x)*f,py-(py-y)*f,w*f,h*f]);},{passive:false});
 let drag=null;s.addEventListener('pointerdown',ev=>{drag={x:ev.clientX,y:ev.clientY,v:vb(s)};s.setPointerCapture(ev.pointerId);});
 s.addEventListener('pointermove',ev=>{if(!drag)return;const r=s.getBoundingClientRect();const [x,y,w,h]=drag.v;
  setVb(s,[x-(ev.clientX-drag.x)/r.width*w,y-(ev.clientY-drag.y)/r.height*h,w,h]);});
 s.addEventListener('pointerup',()=>drag=null);}
function clear(){document.querySelectorAll('.pick.sel').forEach(e=>e.classList.remove('sel'));
 for(const s of svgs){s.querySelectorAll('.hi').forEach(e=>e.classList.remove('hi'));s.classList.remove('focus');}}
document.getElementById('all').addEventListener('click',()=>{clear();for(const s of svgs)setVb(s,s.dataset.full.split(' ').map(Number));});
document.getElementById('fade').addEventListener('click',ev=>{document.body.classList.toggle('fade');ev.target.classList.toggle('on');});
function focus(n){const p=document.querySelector('.pick[data-n="'+n+'"]');const was=p&&p.classList.contains('sel');clear();
 if(was){for(const s of svgs)fit(s,changed(s));return;}
 if(p)p.classList.add('sel');let first=null;
 for(const s of svgs){const els=[...s.querySelectorAll('[data-s]')].filter(e=>e.dataset.s.split(' ').includes(n));
  if(!els.length)continue;s.classList.add('focus');els.forEach(e=>e.classList.add('hi'));
  const ends=new Set();els.filter(e=>e.classList.contains('w')).forEach(w=>{ends.add(w.dataset.a);ends.add(w.dataset.z);});
  s.querySelectorAll('.b').forEach(b=>{if(ends.has(b.dataset.u))b.classList.add('hi');});
  fit(s,[...s.querySelectorAll('.b.hi')]);first=first||s;}
 if(first)first.closest('.page').scrollIntoView({behavior:'smooth',block:'start'});}
document.querySelectorAll('.pick').forEach(p=>p.addEventListener('click',()=>focus(p.dataset.n)));
document.querySelectorAll('.goto').forEach(g=>g.addEventListener('click',()=>{show('pages');clear();focus(g.dataset.n);}));
document.addEventListener('keydown',ev=>{if(ev.key==='f'&&!ev.metaKey&&!ev.ctrlKey)document.body.classList.toggle('formulas');});
"#;
