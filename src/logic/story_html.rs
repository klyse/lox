//! `lox config diff --html`: the explained diff as one self-contained page.
//!
//! Left, the stories with their before/after formulas. Right, every logic
//! page the change touches, drawn at the real block positions: added blocks
//! and wires green, removed ones red and dashed at their old place, blocks
//! with changed settings amber, the rest faded. Clicking a story lights up
//! its blocks and wires and zooms to them; the drawing pans and zooms.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use super::story::{Explained, render};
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
        // anchors of blocks kept from the old side, for removed wires
        for u in a.blocks.keys().filter(|u| b.blocks.contains_key(*u)) {
            for (p, xy) in anchors(a, u, &ins, &outs) {
                pos.entry((true, p)).or_insert(xy);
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
                ends.first().map(|s| s.as_str()).unwrap_or(""),
                ends.get(1).map(|s| s.as_str()).unwrap_or(""),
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
                r#"<g class="b {} {}" data-s="{}" data-u="{u}"><title>{}</title><rect x="{x1}" y="{y1}" width="{w}" height="{h}" rx="40"/>"#,
                s.class(),
                if bl.is_ref() { "ref" } else { "fn" },
                st.iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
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

    // sidebar
    let mut side = String::new();
    let summary = lines
        .first()
        .map(|l| l.text.trim_start_matches("= ").to_string())
        .unwrap_or_default();
    for s in &x.stories {
        let _ = write!(
            side,
            r#"<article class="story" data-n="{}"><h3><span class="n">{}</span> "#,
            s.number, s.number
        );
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
        side.push_str(&names.join(" "));
        side.push_str("</h3>");
        for e in &s.effects {
            let _ = write!(
                side,
                r#"<div class="effect"><div class="target">▸ {}"#,
                esc(&e.target)
            );
            if let Some(p) = &e.page {
                let _ = write!(side, r#" <span class="pg">{}</span>"#, esc(p));
            }
            side.push_str("</div>");
            if let Some(h) = &e.summary {
                let _ = write!(side, r#"<div class="sum">⇒ {}</div>"#, esc(h));
            }
            for (name, ex, mark, class) in [
                ("before", &e.before, "✖", "bf"),
                ("after", &e.after, "✚", "af"),
            ] {
                let label = match (&e.before, &e.after, name) {
                    (None, _, "before") | (_, None, "after") => continue,
                    (None, _, _) => "new",
                    (_, None, _) => "gone",
                    _ => name,
                };
                if let Some(ex) = ex {
                    let _ = write!(
                        side,
                        r#"<div class="side {class}"><span class="lbl">{label}</span><pre>{}</pre></div>"#,
                        esc(&render(ex, mark, s.number).join("\n"))
                    );
                }
            }
            side.push_str("</div>");
        }
        side.push_str("</article>");
    }
    if !x.settings.is_empty() {
        side.push_str(r#"<article class="settings"><h3>Settings</h3><ul>"#);
        for s in &x.settings {
            let _ = write!(side, "<li>{}</li>", esc(s));
        }
        side.push_str("</ul></article>");
    }
    side.push_str(r#"<details><summary>All changes</summary><pre class="details">"#);
    for l in lines.iter().skip(1) {
        let t = l
            .text
            .strip_prefix("# ")
            .map(|p| format!("\n{p}"))
            .unwrap_or_else(|| format!("  {}", l.text));
        side.push_str(&esc(&t));
        side.push('\n');
    }
    side.push_str("</pre></details>");

    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Logic diff · {title}</title><style>{CSS}</style></head><body>
<header><div><b>Logic diff</b> <span class="files">{old} → {new}</span></div><div class="sum-line">{summary}</div>
<div class="legend"><span class="k add">added</span><span class="k del">removed</span><span class="k chg">settings changed</span><span class="k same">unchanged</span><span class="k inv">inverted input</span><button id="all">Whole page</button><button id="fade">Fade unchanged</button></div></header>
<main><aside>{side}</aside><div id="pages">{svgs}</div></main><script>{JS}</script></body></html>"#,
        title = esc(new),
        old = esc(old),
        new = esc(new),
        summary = esc(&summary),
    )
}

const CSS: &str = r#"
:root{--add:#2f9e44;--add-bg:#d3f9d8;--del:#e03131;--del-bg:#ffe3e3;--chg:#f08c00;--chg-bg:#fff3bf;--ink:#1c2430;--mute:#8a94a6;--line:#c5ccd6;--bg:#f6f7f9}
*{box-sizing:border-box}body{margin:0;font:14px/1.45 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;color:var(--ink);background:var(--bg);height:100vh;display:flex;flex-direction:column}
header{padding:10px 18px;background:#fff;border-bottom:1px solid #e3e6eb;display:flex;gap:24px;align-items:center;flex-wrap:wrap}
header .files{color:var(--mute);margin-left:6px}.sum-line{font-weight:600}
.legend{margin-left:auto;display:flex;gap:10px;align-items:center}.k{display:inline-flex;align-items:center;gap:6px;color:var(--mute);font-size:12px}
.k:before{content:"";width:14px;height:10px;border-radius:3px;border:2px solid}.k.add:before{border-color:var(--add);background:var(--add-bg)}.k.del:before{border-color:var(--del);background:var(--del-bg);border-style:dashed}
.k.chg:before{border-color:var(--chg);background:var(--chg-bg)}.k.same:before{border-color:var(--line);background:#fff}.k.inv:before{border-radius:50%;width:10px;border-color:var(--ink);background:#fff}
button{font:inherit;font-size:12px;padding:4px 10px;border:1px solid #d0d5dd;border-radius:6px;background:#fff;cursor:pointer}button.on{background:var(--ink);color:#fff}
main{flex:1;display:flex;min-height:0}aside{width:min(560px,42vw);overflow:auto;padding:14px 16px;border-right:1px solid #e3e6eb;background:#fff}
#pages{flex:1;overflow:auto;padding:14px;display:flex;flex-direction:column;gap:14px}
.page{background:#fff;border:1px solid #e3e6eb;border-radius:10px;display:flex;flex-direction:column;min-height:78vh}.page h2{font-size:14px;margin:0;padding:8px 12px;border-bottom:1px solid #eef0f3}
.canvas{flex:1;width:100%;cursor:grab;user-select:none}.canvas:active{cursor:grabbing}
.story{border:1px solid #e3e6eb;border-radius:10px;padding:10px 12px;margin-bottom:12px;cursor:pointer;transition:box-shadow .15s,border-color .15s}
.story:hover{border-color:#b8c0cc}.story.sel{border-color:var(--ink);box-shadow:0 0 0 2px var(--ink) inset}
.story h3{margin:0 0 6px;font-size:13px;display:flex;flex-wrap:wrap;gap:6px;align-items:center}.n{display:inline-grid;place-items:center;width:22px;height:22px;border-radius:50%;background:var(--ink);color:#fff;font-size:12px}
.tag{font-weight:500;font-size:12px;padding:1px 7px;border-radius:10px}.tag.add{background:var(--add-bg);color:#2b8a3e}.tag.del{background:var(--del-bg);color:#c92a2a}
.effect{margin:8px 0 4px}.target{font-weight:600}.pg{font-weight:400;color:var(--mute);font-size:12px}.sum{margin:2px 0 4px 14px;color:#364fc7}
.side{display:flex;gap:8px;margin-left:14px}.lbl{width:48px;flex:none;font-size:11px;text-transform:uppercase;letter-spacing:.04em;padding-top:3px}
.bf .lbl{color:var(--del)}.af .lbl{color:var(--add)}pre{margin:0;font:12px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace;white-space:pre;overflow-x:auto}
.bf pre{color:#7a3a3a}.settings ul{margin:4px 0;padding-left:18px}.details{color:#444;max-height:40vh;overflow:auto}details{margin-top:8px}summary{cursor:pointer;color:var(--mute)}
.w path,.w .inv,.b rect{vector-effect:non-scaling-stroke}
.w path{fill:none;stroke:var(--line);stroke-width:1px}.w.add path{stroke:var(--add);stroke-width:2.5px}.w.del path{stroke:var(--del);stroke-width:2px;stroke-dasharray:6 4}.w.chg path{stroke:var(--chg);stroke-width:2.5px}
.w .inv{fill:#fff;stroke:var(--ink);stroke-width:1.5px}
.w:hover path{stroke-width:4px}
.b rect{fill:#fff;stroke:#9aa5b5;stroke-width:1px}.b.ref rect{fill:#f1f3f5}.b text{fill:var(--ink);font-family:-apple-system,BlinkMacSystemFont,sans-serif;pointer-events:none}.b .ty{fill:var(--mute)}.b .pa{fill:#495057}
.b.add rect{fill:var(--add-bg);stroke:var(--add);stroke-width:2.5px}.b.del rect{fill:var(--del-bg);stroke:var(--del);stroke-width:2px;stroke-dasharray:6 4}.b.del text{fill:#c92a2a;text-decoration:line-through}.b.chg rect{fill:var(--chg-bg);stroke:var(--chg);stroke-width:2.5px}
body.fade .b.same,body.fade .w.same{opacity:.25}
svg.focus .b,svg.focus .w{opacity:.12;transition:opacity .2s}svg.focus .hi{opacity:1}svg.focus .b.hi rect{filter:drop-shadow(0 0 60px rgba(0,0,0,.25))}
.story .n{transition:transform .15s}.story.sel .n{transform:scale(1.15)}
"#;

const JS: &str = r#"
const svgs=[...document.querySelectorAll('svg.canvas')];
const vb=s=>s.getAttribute('viewBox').split(' ').map(Number);
const setVb=(s,v)=>s.setAttribute('viewBox',v.map(n=>Math.round(n)).join(' '));
function fit(s,els){if(!els.length)return false;let x1=1e12,y1=1e12,x2=-1e12,y2=-1e12;
 for(const e of els){const b=e.getBBox();x1=Math.min(x1,b.x);y1=Math.min(y1,b.y);x2=Math.max(x2,b.x+b.width);y2=Math.max(y2,b.y+b.height);}
 const p=Math.max(800,(x2-x1)*.08);setVb(s,[x1-p,y1-p,x2-x1+2*p,y2-y1+2*p]);return true;}
for(const s of svgs){
 fit(s,[...s.querySelectorAll('.b:not(.same),.w:not(.same)')]);
 s.addEventListener('wheel',ev=>{ev.preventDefault();const [x,y,w,h]=vb(s);const r=s.getBoundingClientRect();
  const f=Math.exp(ev.deltaY*0.0015);const px=x+(ev.clientX-r.left)/r.width*w,py=y+(ev.clientY-r.top)/r.height*h;
  setVb(s,[px-(px-x)*f,py-(py-y)*f,w*f,h*f]);},{passive:false});
 let drag=null;s.addEventListener('pointerdown',ev=>{drag={x:ev.clientX,y:ev.clientY,v:vb(s)};s.setPointerCapture(ev.pointerId);});
 s.addEventListener('pointermove',ev=>{if(!drag)return;const r=s.getBoundingClientRect();const [x,y,w,h]=drag.v;
  setVb(s,[x-(ev.clientX-drag.x)/r.width*w,y-(ev.clientY-drag.y)/r.height*h,w,h]);});
 s.addEventListener('pointerup',()=>drag=null);}
document.getElementById('all').onclick=()=>{for(const s of svgs){s.classList.remove('focus');s.querySelectorAll('.hi').forEach(e=>e.classList.remove('hi'));setVb(s,s.dataset.full.split(' ').map(Number));}
 document.querySelectorAll('.story.sel').forEach(e=>e.classList.remove('sel'));};
document.getElementById('fade').onclick=ev=>{document.body.classList.toggle('fade');ev.target.classList.toggle('on');};
document.querySelectorAll('.story').forEach(a=>a.onclick=()=>{const n=a.dataset.n,was=a.classList.contains('sel');
 history.replaceState(null,'',was?'#':'#story-'+n);
 document.querySelectorAll('.story.sel').forEach(e=>e.classList.remove('sel'));
 for(const s of svgs){s.querySelectorAll('.hi').forEach(e=>e.classList.remove('hi'));s.classList.remove('focus');}
 if(was){for(const s of svgs)fit(s,[...s.querySelectorAll('.b:not(.same),.w:not(.same)')]);return;}
 a.classList.add('sel');let first=null;
 for(const s of svgs){const els=[...s.querySelectorAll('[data-s]')].filter(e=>e.dataset.s.split(' ').includes(n));
  if(!els.length)continue;s.classList.add('focus');els.forEach(e=>e.classList.add('hi'));
  const ends=new Set();els.filter(e=>e.classList.contains('w')).forEach(w=>{ends.add(w.dataset.a);ends.add(w.dataset.z);});
  s.querySelectorAll('.b').forEach(b=>{if(ends.has(b.dataset.u))b.classList.add('hi');});
  fit(s,[...s.querySelectorAll('.b.hi')]);first=first||s;}
 if(first)first.closest('.page').scrollIntoView({behavior:'smooth',block:'start'});});
const m=location.hash.match(/^#story-(\d+)$/);if(m){const a=document.querySelector('.story[data-n="'+m[1]+'"]');if(a){a.click();a.scrollIntoView({block:'start'});}}
"#;
