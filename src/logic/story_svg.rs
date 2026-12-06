//! A story's formula drawn as a small circuit, left to right: the signals it
//! reads on the left, gates in the middle (IEC symbols: `&`, `≥1`, `=1`), the
//! input it drives on the right. An inverted input gets a bubble; blocks the
//! change adds (after) or removes (before) are coloured.

use std::fmt::Write;

use super::story::Expr;

const FONT: f64 = 13.0;
/// Rough width of one character at `FONT`; the page uses a system sans font.
const CH: f64 = 7.4;
const GAP: f64 = 14.0;
const WIRE: f64 = 46.0;
const PIN: f64 = 24.0;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn text_w(s: &str) -> f64 {
    s.chars().count() as f64 * CH
}

/// A laid-out part of the drawing, its origin at the top left.
struct Node {
    w: f64,
    h: f64,
    svg: String,
    /// where the signal leaves, relative to the top left
    out_x: f64,
    out_y: f64,
    /// the signal is inverted on its way out (drawn as a bubble at the pin)
    neg: bool,
}

/// Which side a drawing shows: colours for the blocks the change touched.
#[derive(Clone, Copy)]
pub enum Side {
    Before,
    After,
}

impl Side {
    fn class(self) -> &'static str {
        match self {
            Side::Before => "del",
            Side::After => "add",
        }
    }
}

fn shift(n: &Node, x: f64, y: f64) -> String {
    format!(r#"<g transform="translate({x:.1} {y:.1})">{}</g>"#, n.svg)
}

fn pill(label: &str, class: &str) -> Node {
    let w = text_w(label) + 22.0;
    let h = 28.0;
    let mut svg = String::new();
    let _ = write!(
        svg,
        r#"<g class="dn {class}"><rect width="{w:.1}" height="{h}" rx="14"/><text x="11" y="18.5">{}</text></g>"#,
        esc(label)
    );
    Node {
        w,
        h,
        svg,
        out_x: w,
        out_y: h / 2.0,
        neg: false,
    }
}

/// Inputs stacked on the left, wired into the pins of a box drawn by `body`
/// (given the box's top left, its height and the pin heights).
fn wired_box(
    inputs: Vec<(Option<String>, Node)>,
    box_w: f64,
    min_h: f64,
    caption: Option<(&str, &str)>,
    body: impl Fn(f64, f64, f64, &[f64]) -> String,
) -> Node {
    let cap_h = if caption.is_some() { 20.0 } else { 0.0 };
    let n = inputs.len().max(1);
    let col_w = inputs.iter().map(|(_, c)| c.out_x).fold(0.0, f64::max);
    // a caption wider than its symbol may reach into the wire gap
    let col_over = inputs
        .iter()
        .map(|(_, c)| c.w - c.out_x)
        .fold(0.0, f64::max);
    let kids_h: f64 = inputs.iter().map(|(_, c)| c.h).sum::<f64>()
        + GAP * (inputs.len().saturating_sub(1)) as f64;
    let box_h = (n as f64 * PIN + 12.0).max(min_h);
    let h = kids_h.max(box_h) + cap_h;
    let box_y = cap_h + (h - cap_h - box_h) / 2.0;
    let box_x = if inputs.is_empty() {
        0.0
    } else {
        col_w + WIRE + col_over
    };
    let pins: Vec<f64> = (0..n)
        .map(|i| box_y + box_h * (i as f64 + 1.0) / (n as f64 + 1.0))
        .collect();
    let mut svg = String::new();
    // children, centred as a column next to the box
    let mut y = cap_h + (h - cap_h - kids_h) / 2.0;
    for (i, (_, c)) in inputs.iter().enumerate() {
        // right-aligned on the signal's exit, so every wire starts at a symbol
        let cx = col_w - c.out_x;
        svg.push_str(&shift(c, cx, y));
        let (x1, y1) = (cx + c.out_x, y + c.out_y);
        let (x2, y2) = (box_x, pins[i]);
        let xm = x1 + WIRE * 0.45;
        let end = if c.neg { x2 - 10.0 } else { x2 };
        let _ = write!(
            svg,
            r#"<path class="de" d="M{x1:.1} {y1:.1}H{xm:.1}V{y2:.1}H{end:.1}"/>"#
        );
        if c.neg {
            let _ = write!(
                svg,
                r#"<circle class="dneg" cx="{:.1}" cy="{y2:.1}" r="5"/>"#,
                x2 - 5.0
            );
        }
        y += c.h + GAP;
    }
    svg.push_str(&body(box_x, box_y, box_h, &pins));
    // pin names on top of the box
    for (i, (label, _)) in inputs.iter().enumerate() {
        if let Some(l) = label {
            let _ = write!(
                svg,
                r#"<text class="dpin" x="{:.1}" y="{:.1}">{}</text>"#,
                box_x + 5.0,
                pins[i] + 3.5,
                esc(l)
            );
        }
    }
    if let Some((title, class)) = caption {
        let _ = write!(
            svg,
            r#"<text class="dcap {class}" x="{:.1}" y="{:.1}">{}</text>"#,
            box_x,
            box_y - 6.0,
            esc(title)
        );
    }
    let cap_w = caption.map(|(t, _)| text_w(t)).unwrap_or(0.0);
    Node {
        w: (box_x + box_w).max(box_x + cap_w),
        h,
        svg,
        out_x: box_x + box_w,
        out_y: box_y + box_h / 2.0,
        neg: false,
    }
}

fn lay(e: &Expr, side: Side, story: usize) -> Node {
    let changed = |c: bool| if c { side.class() } else { "same" };
    match e {
        Expr::Leaf { label } => pill(label, "sig"),
        Expr::Unwired => pill("nothing", "none"),
        Expr::Not { of } => {
            let mut n = lay(of, side, story);
            n.neg = !n.neg;
            n
        }
        Expr::SeeAbove { block, story: s } => {
            let where_ = if *s == story {
                "↑ above".to_string()
            } else {
                format!("↑ story {s}")
            };
            pill(
                &format!("{}  {where_}", block.title),
                &format!("ref {}", changed(block.changed)),
            )
        }
        Expr::Op { op, block, of } => {
            let sym = match op.as_str() {
                "AND" => "&",
                "OR" => "≥1",
                _ => "=1",
            };
            let kids = of.iter().map(|k| (None, lay(k, side, story))).collect();
            let class = block
                .as_ref()
                .map(|b| changed(b.changed))
                .unwrap_or("wired");
            let caption = block.as_ref().map(|b| (b.title.as_str(), class));
            wired_box(kids, 44.0, 44.0, caption, |x, y, h, _| {
                format!(
                    r#"<g class="dn gate {class}"><rect x="{x:.1}" y="{y:.1}" width="44" height="{h:.1}" rx="4"/><text class="sym" x="{:.1}" y="{:.1}">{}</text></g>"#,
                    x + 22.0,
                    y + h / 2.0 + 5.0,
                    esc(sym)
                )
            })
        }
        Expr::Choose {
            block,
            select,
            when_on,
            when_off,
        } => {
            let kids = vec![
                (Some("sel".to_string()), lay(select, side, story)),
                (Some("0".to_string()), lay(when_off, side, story)),
                (Some("1".to_string()), lay(when_on, side, story)),
            ];
            let class = changed(block.changed);
            wired_box(
                kids,
                52.0,
                96.0,
                Some((&block.title, class)),
                |x, y, h, _| {
                    // a multiplexer: a trapezoid, wide at the inputs
                    format!(
                        r#"<g class="dn gate {class}"><path d="M{x:.1} {y:.1}L{:.1} {:.1}V{:.1}L{x:.1} {:.1}Z"/><text class="sym small" x="{:.1}" y="{:.1}">MUX</text></g>"#,
                        x + 52.0,
                        y + 14.0,
                        y + h - 14.0,
                        y + h,
                        x + 30.0,
                        y + h / 2.0 + 4.0
                    )
                },
            )
        }
        Expr::Block {
            block,
            params,
            inputs,
        } => {
            let kids = inputs
                .iter()
                .map(|(k, e)| (Some(k.clone()), lay(e, side, story)))
                .collect::<Vec<_>>();
            let class = changed(block.changed);
            let lines: Vec<String> = std::iter::once(block.typ.clone())
                .chain(params.iter().map(|(k, v)| format!("{k} {v}")))
                .collect();
            let pin_w = inputs
                .iter()
                .map(|(k, _)| text_w(k) * 0.85)
                .fold(0.0, f64::max);
            let box_w = lines.iter().map(|l| text_w(l) * 0.9).fold(60.0, f64::max) + pin_w + 24.0;
            let min_h = 18.0 * lines.len() as f64 + 16.0;
            wired_box(
                kids,
                box_w,
                min_h,
                Some((&block.title, class)),
                move |x, y, h, _| {
                    let mut s = format!(
                        r#"<g class="dn box {class}"><rect x="{x:.1}" y="{y:.1}" width="{box_w:.1}" height="{h:.1}" rx="6"/>"#
                    );
                    let tx = x + pin_w + 14.0;
                    let top = y + (h - 18.0 * lines.len() as f64) / 2.0 + 13.0;
                    for (i, l) in lines.iter().enumerate() {
                        let _ = write!(
                            s,
                            r#"<text class="{}" x="{tx:.1}" y="{:.1}">{}</text>"#,
                            if i == 0 { "ty" } else { "pa" },
                            top + 18.0 * i as f64,
                            esc(l)
                        );
                    }
                    s.push_str("</g>");
                    s
                },
            )
        }
    }
}

/// The formula `e` driving input `target`, as an inline SVG.
pub fn diagram(e: &Expr, target: &str, side: Side, story: usize) -> String {
    let root = lay(e, side, story);
    let t = pill(target, "target");
    let x2 = root.w.max(root.out_x + WIRE * 0.5) + WIRE * 0.5;
    let h = root.h.max(t.h) + 8.0;
    let ry = (h - root.h) / 2.0;
    let ty = ry + root.out_y - t.h / 2.0;
    let (y1, w) = (ry + root.out_y, x2 + t.w + 4.0);
    let mut svg = format!(
        r#"<svg class="dg" viewBox="-4 -4 {:.0} {:.0}" width="{:.0}" xmlns="http://www.w3.org/2000/svg" font-size="{FONT}">"#,
        w + 8.0,
        h + 8.0,
        w + 8.0
    );
    svg.push_str(&shift(&root, 0.0, ry));
    let end = if root.neg { x2 - 10.0 } else { x2 };
    let _ = write!(
        svg,
        r#"<path class="de out" d="M{:.1} {y1:.1}H{end:.1}"/>"#,
        root.out_x
    );
    if root.neg {
        let _ = write!(
            svg,
            r#"<circle class="dneg" cx="{:.1}" cy="{y1:.1}" r="5"/>"#,
            x2 - 5.0
        );
    }
    svg.push_str(&shift(&t, x2, ty));
    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::story::BlockTag;

    fn leaf(s: &str) -> Expr {
        Expr::Leaf { label: s.into() }
    }

    #[test]
    fn draws_gates_bubbles_and_the_target() {
        let e = Expr::Op {
            op: "AND".into(),
            block: Some(BlockTag {
                uuid: "u".into(),
                title: "Release <1>".into(),
                typ: "And".into(),
                changed: true,
            }),
            of: vec![
                leaf("Demand.Q"),
                Expr::Not {
                    of: Box::new(leaf("Fault.Q")),
                },
            ],
        };
        let svg = diagram(&e, "Pump.I", Side::After, 1);
        assert!(svg.starts_with("<svg class=\"dg\""));
        assert_eq!(
            svg.matches("class=\"dneg\"").count(),
            1,
            "one bubble for NOT"
        );
        assert!(svg.contains(">&amp;</text>"), "AND drawn as &");
        assert!(svg.contains("class=\"dn gate add\""), "new gate in green");
        assert!(svg.contains("Release &lt;1&gt;"), "titles escaped");
        assert!(svg.contains(">Pump.I</text>"));
        assert_eq!(svg.matches("class=\"de\"").count(), 2, "a wire per input");
    }
}
