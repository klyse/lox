//! `lox config diff --explain`: what a change *does*, not just what it touched.
//!
//! A logic diff lists blocks and wires; a reader then has to rebuild the
//! logic in their head. This module does that for them. Every existing input
//! whose wires changed is a *root* (a relay, a block's `Disable`, …), and so is
//! every new block that ends the chain (a notification sender). For each root
//! it writes the signal that reaches it as a formula, before and after: gates
//! become `AND`/`OR`/`NOT`, inverted inputs `NOT`, several wires into one input
//! `OR` (`AND` on an And gate's input), a multiplexer `IF … ELSE …`. The formula is expanded through the
//! blocks the change added (or, before, removed) and stops at blocks that were
//! there all along, which stay named leaves. Roots that share new logic form
//! one story, and a new block is spelled out once and referenced after.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;

use super::{Logic, param_text};

/// (page, label, port uuid) of an end of the change.
type RootKey = (String, String, String);

/// A signal as a formula.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Expr {
    /// A connector of a block the change did not touch (`Sensor.Q`).
    Leaf { label: String },
    /// Nothing is wired.
    Unwired,
    /// `NOT x`: an inverted input or a `Not` block.
    Not { of: Box<Expr> },
    /// `AND`/`OR`/`XOR` of a gate, or `OR` of several wires into one input
    /// (`AND` on an And gate's input).
    /// `block` names the gate when it is a block (and whether it is new).
    Op {
        op: String,
        block: Option<BlockTag>,
        of: Vec<Expr>,
    },
    /// `IF select THEN when_on ELSE when_off`.
    Choose {
        block: BlockTag,
        select: Box<Expr>,
        when_on: Box<Expr>,
        when_off: Box<Expr>,
    },
    /// Any other block: its type, parameters and wired inputs.
    Block {
        block: BlockTag,
        params: Vec<(String, String)>,
        inputs: Vec<(String, Expr)>,
    },
    /// A new block already spelled out in an earlier story.
    SeeAbove { block: BlockTag, story: usize },
}

/// A block inside a formula.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockTag {
    #[serde(skip)]
    pub uuid: String,
    pub title: String,
    #[serde(rename = "type")]
    pub typ: String,
    /// Added by the change (`after`) or removed by it (`before`).
    pub changed: bool,
}

/// One input whose signal changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Effect {
    /// `Block.Key` of the input, refs folded to the hardware.
    pub target: String,
    /// The input's connector UUID.
    #[serde(skip)]
    pub port: String,
    pub page: Option<String>,
    /// `None`: the input (or its block) is new.
    pub before: Option<Expr>,
    /// `None`: the input (or its block) is gone.
    pub after: Option<Expr>,
    /// The change in words, when the new signal only adds a condition to
    /// the old one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Effects that share new logic.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Story {
    pub number: usize,
    /// UUIDs of the blocks the story adds, removes or changes the inputs of
    #[serde(skip)]
    pub blocks: Vec<String>,
    pub effects: Vec<Effect>,
    /// Blocks the story adds (titles).
    pub adds: Vec<String>,
    /// Blocks the story removes (titles).
    pub removes: Vec<String>,
}

/// The explained diff: stories, then parameter changes of blocks that stayed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Explained {
    pub stories: Vec<Story>,
    /// `Block · Key  old → new`
    pub settings: Vec<String>,
}

const GATES: &[(&str, &str)] = &[("And", "AND"), ("Or", "OR"), ("Xor", "XOR")];
const MAX_DEPTH: usize = 12;

/// Incoming folded sources per sink connector: `sink → [(source, inverted)]`.
fn incoming(l: &Logic) -> HashMap<String, Vec<(String, bool)>> {
    let mut m: HashMap<String, Vec<(String, bool)>> = HashMap::new();
    for (s, d, inv) in l.folded_wires_inv() {
        m.entry(d).or_default().push((s, inv));
    }
    for v in m.values_mut() {
        v.sort();
    }
    m
}

struct Side<'a> {
    l: &'a Logic,
    inc: HashMap<String, Vec<(String, bool)>>,
    /// Blocks to spell out: added (new side) or removed (old side).
    changed: &'a HashSet<String>,
}

impl Side<'_> {
    fn tag(&self, uuid: &str) -> BlockTag {
        let b = &self.l.blocks[uuid];
        BlockTag {
            uuid: uuid.to_string(),
            title: self.l.label(uuid),
            typ: b.typ.clone(),
            changed: self.changed.contains(uuid),
        }
    }

    /// The signal arriving at sink connector `port`.
    /// Several wires are joined with `OR`, on an And gate's input with `AND`
    /// (the Miniserver ANDs them there).
    fn input(&self, port: &str, ctx: &mut Ctx) -> Expr {
        let join = match self.l.port_owner.get(port) {
            Some((owner, _)) if self.l.blocks.get(owner).is_some_and(|b| b.typ == "And") => "AND",
            _ => "OR",
        };
        let srcs = self.inc.get(port).cloned().unwrap_or_default();
        let inv_port = self.l.inverted.contains(port);
        let mut items: Vec<Expr> = srcs
            .iter()
            .map(|(s, inv)| {
                let e = self.source(s, ctx);
                // the flag sits on the sink: applied once below when it is the port's own
                if *inv && !inv_port { not(e) } else { e }
            })
            .collect();
        let e = match items.len() {
            0 => Expr::Unwired,
            1 => items.remove(0),
            _ => Expr::Op {
                op: join.into(),
                block: None,
                of: items,
            },
        };
        if inv_port && !matches!(e, Expr::Unwired) {
            not(e)
        } else {
            e
        }
    }

    /// The signal leaving source connector `port`.
    fn source(&self, port: &str, ctx: &mut Ctx) -> Expr {
        let Some((owner, key)) = self.l.port_owner.get(port) else {
            return Expr::Leaf {
                label: port.to_string(),
            };
        };
        if !self.changed.contains(owner) || ctx.depth >= MAX_DEPTH || ctx.path.contains(owner) {
            return Expr::Leaf {
                label: self.l.port_label(port),
            };
        }
        if let Some(&n) = ctx.told.get(owner) {
            return Expr::SeeAbove {
                block: self.tag(owner),
                story: n,
            };
        }
        ctx.path.push(owner.clone());
        ctx.depth += 1;
        let e = self.block(owner, key, ctx);
        ctx.depth -= 1;
        ctx.path.pop();
        ctx.spelled.insert(owner.clone());
        e
    }

    /// A changed block's output as a formula of its inputs.
    fn block(&self, uuid: &str, _out_key: &str, ctx: &mut Ctx) -> Expr {
        let b = &self.l.blocks[uuid];
        let ports = self.l.ports.get(uuid).cloned().unwrap_or_default();
        let wired: Vec<(String, String)> = ports
            .iter()
            .filter(|(_, p)| self.inc.contains_key(p))
            .cloned()
            .collect();
        let tag = self.tag(uuid);
        if let Some((_, op)) = GATES.iter().find(|(t, _)| *t == b.typ) {
            let mut of: Vec<Expr> = wired.iter().map(|(_, p)| self.input(p, ctx)).collect();
            // an unwired inverted input is a constant: 1 for the default 0
            // (it decides an OR), else `NOT v`
            for (k, p) in &ports {
                if !self.inc.contains_key(p) && self.l.inverted.contains(p) {
                    let label = b
                        .params
                        .iter()
                        .find(|x| x.inverted && &x.key == k)
                        .map(|x| x.value.clone())
                        .unwrap_or_else(|| "1".into());
                    of.push(Expr::Leaf { label });
                }
            }
            return Expr::Op {
                op: (*op).into(),
                block: Some(tag),
                of,
            };
        }
        if b.typ == "Not" {
            let of = wired
                .first()
                .map(|(_, p)| self.input(p, ctx))
                .unwrap_or(Expr::Unwired);
            return not(of);
        }
        if b.typ == "AnalogMultiplexer2" {
            let get = |k: &str, ctx: &mut Ctx| {
                wired
                    .iter()
                    .find(|(key, _)| key == k)
                    .map(|(_, p)| self.input(p, ctx))
                    .unwrap_or(Expr::Unwired)
            };
            let select = get("Select", ctx);
            let off = get("Input1", ctx);
            let on = get("Input2", ctx);
            return Expr::Choose {
                block: tag,
                select: Box::new(select),
                when_on: Box::new(on),
                when_off: Box::new(off),
            };
        }
        let params = b
            .shown_params(false)
            .map(|p| {
                let v = if p.inverted && p.value == "1" {
                    "on".to_string()
                } else {
                    param_text(&b.typ, &p.key, &p.value)
                };
                (p.key.clone(), v)
            })
            .collect();
        let inputs = wired
            .iter()
            .map(|(k, p)| (k.clone(), self.input(p, ctx)))
            .collect();
        Expr::Block {
            block: tag,
            params,
            inputs,
        }
    }
}

#[derive(Default)]
struct Ctx {
    depth: usize,
    path: Vec<String>,
    /// changed blocks spelled out in this effect
    spelled: BTreeSet<String>,
    /// changed blocks spelled out in an earlier story → its number
    told: HashMap<String, usize>,
}

fn not(e: Expr) -> Expr {
    match e {
        Expr::Not { of } => *of,
        e => Expr::Not { of: Box::new(e) },
    }
}

/// Explain the change from `a` to `b`.
pub fn explain(a: &Logic, b: &Logic) -> Explained {
    let added: HashSet<String> = b
        .blocks
        .keys()
        .filter(|u| !a.blocks.contains_key(*u))
        .cloned()
        .collect();
    let removed: HashSet<String> = a
        .blocks
        .keys()
        .filter(|u| !b.blocks.contains_key(*u))
        .cloned()
        .collect();
    let old = Side {
        l: a,
        inc: incoming(a),
        changed: &removed,
    };
    let new = Side {
        l: b,
        inc: incoming(b),
        changed: &added,
    };
    // roots: inputs of blocks present on both sides whose sources changed …
    let mut roots: BTreeMap<RootKey, (Option<String>, Option<String>)> = BTreeMap::new();
    let sinks: BTreeSet<&String> = old.inc.keys().chain(new.inc.keys()).collect();
    for d in sinks {
        if old.inc.get(d) == new.inc.get(d) {
            continue;
        }
        let side = if b.port_owner.contains_key(d) { b } else { a };
        let Some((owner, _)) = side.port_owner.get(d) else {
            continue;
        };
        if added.contains(owner) || removed.contains(owner) {
            continue;
        }
        let key = (page_key(side, owner), side.port_label(d), d.clone());
        roots.insert(
            key,
            (
                a.port_owner.contains_key(d).then(|| d.clone()),
                b.port_owner.contains_key(d).then(|| d.clone()),
            ),
        );
    }
    // … and the last blocks of new (removed) chains: they drive nothing
    for (side, set, is_new) in [(b, &added, true), (a, &removed, false)] {
        for u in set {
            if side.blocks[u].is_ref() || side.drives_anything(u) || !side.has_inputs(u) {
                continue;
            }
            for (_, p) in side.ports.get(u).into_iter().flatten() {
                if side.wires_in.get(p).is_some_and(|v| !v.is_empty()) {
                    let key = (page_key(side, u), side.port_label(p), p.clone());
                    let v = if is_new {
                        (None, Some(p.clone()))
                    } else {
                        (Some(p.clone()), None)
                    };
                    roots.insert(key, v);
                }
            }
        }
    }
    // effects, with the changed blocks each one spells out
    let mut told: HashMap<String, usize> = HashMap::new();
    let mut raw: Vec<(Effect, BTreeSet<String>)> = Vec::new();
    for ((page, target, port), (pa, pb)) in roots {
        let mut ctx = Ctx {
            told: told.clone(),
            ..Ctx::default()
        };
        let before = pa.map(|p| old.input(&p, &mut ctx));
        let mut used = std::mem::take(&mut ctx.spelled);
        let after = pb.map(|p| new.input(&p, &mut ctx));
        used.extend(ctx.spelled);
        if before == after {
            continue;
        }
        let summary = headline(before.as_ref(), after.as_ref());
        raw.push((
            Effect {
                target,
                port,
                page: (!page.is_empty()).then_some(page),
                before,
                after,
                summary,
            },
            used,
        ));
        // story numbers are known only once stories form; fixed below
        for u in &raw.last().unwrap().1 {
            told.entry(u.clone()).or_insert(0);
        }
    }
    // stories: effects joined by the changed blocks they spell out or
    // reference; numbered by first appearance
    let n = raw.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], i: usize) -> usize {
        if p[i] != i {
            let r = find(p, p[i]);
            p[i] = r;
        }
        p[i]
    }
    let touched: Vec<BTreeSet<String>> = raw
        .iter()
        .map(|(e, used)| {
            let mut all = used.clone();
            let mut refs = Vec::new();
            collect_refs(e.before.as_ref(), &mut refs);
            collect_refs(e.after.as_ref(), &mut refs);
            all.extend(refs);
            all
        })
        .collect();
    let mut first: HashMap<&str, usize> = HashMap::new();
    for (i, set) in touched.iter().enumerate() {
        for u in set {
            match first.get(u.as_str()) {
                Some(&j) => {
                    let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                    parent[ri.max(rj)] = ri.min(rj);
                }
                None => {
                    first.insert(u, i);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    let mut story_of: HashMap<String, usize> = HashMap::new();
    let mut stories = Vec::new();
    for (num, (_, members)) in groups.into_iter().enumerate() {
        let number = num + 1;
        let mut adds = BTreeSet::new();
        let mut removes = BTreeSet::new();
        for &i in &members {
            for u in &raw[i].1 {
                story_of.entry(u.clone()).or_insert(number);
            }
            for u in &touched[i] {
                if added.contains(u) {
                    adds.insert(b.label(u));
                } else if removed.contains(u) {
                    removes.insert(a.label(u));
                }
            }
        }
        let mut blocks: BTreeSet<String> = members
            .iter()
            .flat_map(|&i| touched[i].iter().cloned())
            .collect();
        for &i in &members {
            let p = &raw[i].0.port;
            for l in [a, b] {
                if let Some((o, _)) = l.port_owner.get(p) {
                    blocks.insert(o.clone());
                    // the refs that stand for it on a page
                    for (u, bl) in &l.blocks {
                        if bl.mirrors.as_deref() == Some(o.as_str()) {
                            blocks.insert(u.clone());
                        }
                    }
                }
            }
        }
        stories.push(Story {
            number,
            blocks: blocks.into_iter().collect(),
            effects: members.iter().map(|&i| raw[i].0.clone()).collect(),
            adds: adds.into_iter().collect(),
            removes: removes.into_iter().collect(),
        });
    }
    for s in &mut stories {
        for e in &mut s.effects {
            for x in [e.before.as_mut(), e.after.as_mut()].into_iter().flatten() {
                fix_refs(x, &story_of);
            }
        }
    }
    Explained {
        stories,
        settings: settings(a, b),
    }
}

/// `old AND x` → "now only if also x", `old OR x` → "now also when x", and
/// the same inside an inverted input.
/// How `after` widens `before`: what a gate or multiplexer put in front of it.
enum Gain {
    /// `before AND x`: the input now also needs `x`
    Needs(Vec<String>),
    /// `before OR x`: the input now also follows `x`
    Also(Vec<String>),
    /// a multiplexer that keeps `before` while `select` is on, else `other`
    KeptWhileOn { select: String, other: String },
    /// a multiplexer that keeps `before` while `select` is off, else `other`
    KeptWhileOff { select: String, other: String },
    /// another block now sits between `before` and the input
    Through(String),
}

fn gain(b: &Expr, a: &Expr) -> Option<Gain> {
    // what `of` has beyond `old`, as short names
    let rest = |of: &[Expr], old: &Expr| -> Option<Vec<String>> {
        let flat = |e: &Expr| match e {
            Expr::Op {
                block: None, of, ..
            } => of.clone(),
            e => vec![e.clone()],
        };
        let mut news: Vec<Expr> = of.iter().flat_map(flat).collect();
        for o in flat(old) {
            let i = news.iter().position(|n| *n == o)?;
            news.remove(i);
        }
        (!news.is_empty()).then(|| news.iter().map(short).collect())
    };
    let not = |xs: Vec<String>| xs.into_iter().map(|x| format!("NOT {x}")).collect();
    match (b, a) {
        (_, Expr::Op { op, of, .. }) if op == "AND" => Some(Gain::Needs(rest(of, b)?)),
        (_, Expr::Op { op, of, .. }) if op == "OR" => Some(Gain::Also(rest(of, b)?)),
        // NOT (x OR y) = NOT x AND NOT y; NOT (x AND y) = NOT x OR NOT y
        (Expr::Not { of: bo }, Expr::Not { of: ao }) => match ao.as_ref() {
            Expr::Op { op, of, .. } if op == "OR" => Some(Gain::Needs(not(rest(of, bo)?))),
            Expr::Op { op, of, .. } if op == "AND" => Some(Gain::Also(not(rest(of, bo)?))),
            _ => None,
        },
        (
            _,
            Expr::Choose {
                select,
                when_on,
                when_off,
                ..
            },
        ) if b == when_on.as_ref() => Some(Gain::KeptWhileOn {
            select: short(select),
            other: short(when_off),
        }),
        (
            _,
            Expr::Choose {
                select,
                when_on,
                when_off,
                ..
            },
        ) if b == when_off.as_ref() => Some(Gain::KeptWhileOff {
            select: short(select),
            other: short(when_on),
        }),
        (_, Expr::Block { block, inputs, .. }) if inputs.iter().any(|(_, e)| e == b) => {
            Some(Gain::Through(format!("{} ({})", block.title, block.typ)))
        }
        _ => None,
    }
}

/// One line on what changed for an input: what was put in front of the old
/// signal, or (read backwards) what was taken away.
fn headline(before: Option<&Expr>, after: Option<&Expr>) -> Option<String> {
    let (b, a) = (before?, after?);
    if let Some(g) = gain(b, a) {
        let was = short(b);
        return Some(match g {
            Gain::Needs(x) => format!("now only if also: {}", x.join(", ")),
            Gain::Also(x) => format!("now also when: {}", x.join(", ")),
            Gain::KeptWhileOn { select, other } => {
                format!("was always {was}; now only while {select}, else {other}")
            }
            Gain::KeptWhileOff { select, other } => {
                format!("was always {was}; now {other} while {select}")
            }
            Gain::Through(x) => format!("now through {x}"),
        });
    }
    let now = short(a);
    Some(match gain(a, b)? {
        Gain::Needs(x) => format!("no longer needs: {}", x.join(", ")),
        Gain::Also(x) => format!("no longer when: {}", x.join(", ")),
        Gain::KeptWhileOn { select, other } => {
            format!("now always {now}; was {other} unless {select}")
        }
        Gain::KeptWhileOff { select, other } => {
            format!("now always {now}; was {other} while {select}")
        }
        Gain::Through(x) => format!("no longer through {x}"),
    })
}

/// A short name for an expression in a sentence.
fn short(e: &Expr) -> String {
    // a join inside NOT or another join needs brackets: `NOT (a AND b)`
    let part = |x: &Expr| match x {
        Expr::Op { block: None, .. } => format!("({})", short(x)),
        _ => short(x),
    };
    match e {
        Expr::Leaf { label } => label.clone(),
        Expr::Unwired => "nothing".into(),
        Expr::Not { of } => format!("NOT {}", part(of)),
        Expr::Op { block: Some(b), .. }
        | Expr::Choose { block: b, .. }
        | Expr::Block { block: b, .. }
        | Expr::SeeAbove { block: b, .. } => b.title.clone(),
        Expr::Op { op, of, .. } => of
            .iter()
            .map(part)
            .collect::<Vec<_>>()
            .join(&format!(" {op} ")),
    }
}

fn page_key(l: &Logic, uuid: &str) -> String {
    l.blocks
        .get(uuid)
        .and_then(|b| b.page.clone())
        .unwrap_or_default()
}

fn collect_refs(e: Option<&Expr>, out: &mut Vec<String>) {
    let Some(e) = e else { return };
    match e {
        Expr::SeeAbove { block, .. } => out.push(block.uuid.clone()),
        Expr::Not { of } => collect_refs(Some(of), out),
        Expr::Op { of, .. } => of.iter().for_each(|x| collect_refs(Some(x), out)),
        Expr::Choose {
            select,
            when_on,
            when_off,
            ..
        } => {
            for x in [select, when_on, when_off] {
                collect_refs(Some(x), out);
            }
        }
        Expr::Block { inputs, .. } => inputs.iter().for_each(|(_, x)| collect_refs(Some(x), out)),
        Expr::Leaf { .. } | Expr::Unwired => {}
    }
}

fn fix_refs(e: &mut Expr, story: &HashMap<String, usize>) {
    match e {
        Expr::SeeAbove { block, story: n } => {
            if let Some(s) = story.get(&block.uuid) {
                *n = *s;
            }
        }
        Expr::Not { of } => fix_refs(of, story),
        Expr::Op { of, .. } => of.iter_mut().for_each(|x| fix_refs(x, story)),
        Expr::Choose {
            select,
            when_on,
            when_off,
            ..
        } => {
            for x in [select, when_on, when_off] {
                fix_refs(x, story);
            }
        }
        Expr::Block { inputs, .. } => inputs.iter_mut().for_each(|(_, x)| fix_refs(x, story)),
        Expr::Leaf { .. } | Expr::Unwired => {}
    }
}

/// Parameter changes of blocks present on both sides.
fn settings(a: &Logic, b: &Logic) -> Vec<String> {
    let mut out = Vec::new();
    let mut uuids: Vec<&String> = b
        .order
        .iter()
        .filter(|u| a.blocks.contains_key(*u))
        .collect();
    uuids.dedup();
    for u in uuids {
        let (x, y) = (&a.blocks[u], &b.blocks[u]);
        let keys: BTreeSet<&str> = x
            .params
            .iter()
            .chain(y.params.iter())
            .map(|p| p.key.as_str())
            .collect();
        for k in keys {
            let v = |bl: &super::Block| {
                bl.params
                    .iter()
                    .find(|p| p.key == k)
                    .map(|p| param_text(&bl.typ, k, &p.value))
            };
            let (va, vb) = (v(x), v(y));
            if va != vb {
                out.push(format!(
                    "{} · {}  {} → {}",
                    b.label(u),
                    k,
                    va.unwrap_or_else(|| "—".into()),
                    vb.unwrap_or_else(|| "—".into())
                ));
            }
        }
    }
    out
}

// ── Text ────────────────────────────────────────────────────────────────────

/// Short enough for one line.
const INLINE: usize = 72;

fn tag_text(t: &BlockTag, mark: &str) -> String {
    if t.changed {
        format!("{} {}", t.title, mark)
    } else {
        t.title.clone()
    }
}

/// One line, or `None` when it needs a tree.
fn inline(e: &Expr, mark: &str, cur: usize) -> Option<String> {
    let s = match e {
        Expr::Leaf { label } => label.clone(),
        Expr::Unwired => "(nothing)".into(),
        Expr::Not { of } => match **of {
            Expr::Leaf { .. } | Expr::SeeAbove { .. } => format!("NOT {}", inline(of, mark, cur)?),
            _ => format!("NOT ({})", inline(of, mark, cur)?),
        },
        Expr::Op { op, block, of } => {
            if block.as_ref().is_some_and(|b| b.changed) {
                return None;
            }
            let parts: Option<Vec<String>> = of
                .iter()
                .map(|x| {
                    let s = inline(x, mark, cur)?;
                    Some(if matches!(x, Expr::Op { .. }) {
                        format!("({s})")
                    } else {
                        s
                    })
                })
                .collect();
            parts?.join(&format!(" {op} "))
        }
        Expr::SeeAbove { block, story } if *story == cur => {
            format!("{} (see above)", tag_text(block, mark))
        }
        Expr::SeeAbove { block, story } => {
            format!("{} (see story {})", tag_text(block, mark), story)
        }
        Expr::Choose { .. } | Expr::Block { .. } => return None,
    };
    (s.chars().count() <= INLINE).then_some(s)
}

/// The formula as lines: one, or a tree.
pub fn render(e: &Expr, mark: &str, cur: usize) -> Vec<String> {
    if let Some(s) = inline(e, mark, cur) {
        return vec![s];
    }
    let mut out = Vec::new();
    tree(e, mark, cur, "", "", &mut out);
    out
}

fn tree(e: &Expr, mark: &str, cur: usize, head: &str, pad: &str, out: &mut Vec<String>) {
    let kids = |label: String, items: Vec<(String, &Expr)>, out: &mut Vec<String>| {
        out.push(format!("{head}{label}"));
        let n = items.len();
        for (i, (k, x)) in items.into_iter().enumerate() {
            let last = i + 1 == n;
            let (h, p) = if last {
                ("└─ ", "   ")
            } else {
                ("├─ ", "│  ")
            };
            tree(
                x,
                mark,
                cur,
                &format!("{pad}{h}{k}"),
                &format!("{pad}{p}"),
                out,
            );
        }
    };
    if let Some(s) = inline(e, mark, cur) {
        out.push(format!("{head}{s}"));
        return;
    }
    match e {
        Expr::Not { of } => {
            // NOT folds into the head of its operand
            tree(of, mark, cur, &format!("{head}NOT "), pad, out);
        }
        Expr::Op { op, block, of } => {
            let label = match block {
                Some(b) => format!("{} ({op})", tag_text(b, mark)),
                None => op.clone(),
            };
            kids(label, of.iter().map(|x| (String::new(), x)).collect(), out);
        }
        Expr::Choose {
            block,
            select,
            when_on,
            when_off,
        } => {
            let sel = inline(select, mark, cur).unwrap_or_else(|| "Select".into());
            kids(
                format!("{} (multiplexer)", tag_text(block, mark)),
                vec![
                    (format!("while {sel}: "), when_on.as_ref()),
                    ("otherwise: ".into(), when_off.as_ref()),
                ],
                out,
            );
        }
        Expr::Block {
            block,
            params,
            inputs,
        } => {
            let ps = params
                .iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(" · ");
            let label = if ps.is_empty() {
                format!("{} ({})", tag_text(block, mark), block.typ)
            } else {
                format!("{} ({}: {ps})", tag_text(block, mark), block.typ)
            };
            kids(
                label,
                inputs.iter().map(|(k, x)| (format!("{k}: "), x)).collect(),
                out,
            );
        }
        Expr::Leaf { .. } | Expr::Unwired | Expr::SeeAbove { .. } => {
            out.push(format!(
                "{head}{}",
                inline(e, mark, cur).unwrap_or_default()
            ));
        }
    }
}

/// The explained diff as text lines.
pub fn text(x: &Explained) -> Vec<String> {
    let mut out = Vec::new();
    if x.stories.is_empty() && x.settings.is_empty() {
        return out;
    }
    out.push("What it does".into());
    out.push("━━━━━━━━━━━━".into());
    for s in &x.stories {
        out.push(String::new());
        let adds = if s.adds.is_empty() {
            String::new()
        } else {
            format!("  ✚ {}", s.adds.join(", "))
        };
        let rem = if s.removes.is_empty() {
            String::new()
        } else {
            format!("  ✖ {}", s.removes.join(", "))
        };
        out.push(format!("Story {}{adds}{rem}", s.number));
        for e in &s.effects {
            let page = e
                .page
                .as_deref()
                .map(|p| format!("   [{p}]"))
                .unwrap_or_default();
            out.push(format!("  ▸ {}{page}", e.target));
            if let Some(h) = &e.summary {
                out.push(format!("      ⇒ {h}"));
            }
            let cur = s.number;
            let side = |name: &str, x: &Option<Expr>, mark: &str, out: &mut Vec<String>| {
                let lines = match x {
                    Some(x) => render(x, mark, cur),
                    None => vec!["(new)".into()],
                };
                for (i, l) in lines.iter().enumerate() {
                    let lead = if i == 0 { name } else { "" };
                    out.push(format!("      {lead:<7}{l}"));
                }
            };
            match (&e.before, &e.after) {
                (None, Some(af)) => side("new", &Some(af.clone()), "✚", &mut out),
                (Some(bf), None) => side("gone", &Some(bf.clone()), "✖", &mut out),
                _ => {
                    side("before", &e.before, "✖", &mut out);
                    side("after", &e.after, "✚", &mut out);
                }
            }
        }
    }
    if !x.settings.is_empty() {
        out.push(String::new());
        out.push("Settings".into());
        for s in &x.settings {
            out.push(format!("  ~ {s}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uid(n: u32) -> String {
        format!("2e000000-0000-0003-ffff{:012}", n)
    }

    /// `<Co>` with optional inversion and incoming wires.
    fn co(k: &str, u: u32, inv: bool, from: &[u32]) -> String {
        let ins: String = from
            .iter()
            .map(|f| format!("<In Input=\"{}\"/>", uid(*f)))
            .collect();
        let inv = if inv { " Inv=\"true\"" } else { "" };
        format!("<Co K=\"{k}\"{inv} U=\"{}\">{ins}</Co>", uid(u))
    }

    fn c(typ: &str, u: u32, title: &str, body: &[String]) -> String {
        format!(
            "<C Type=\"{typ}\" V=\"175\" U=\"{}\" Title=\"{title}\" Px=\"{}\" Py=\"96\" Px2=\"{}\" Py2=\"792\">{}</C>\r\n",
            uid(u),
            u * 100,
            u * 100 + 1344,
            body.concat()
        )
    }

    fn doc(page: String) -> Logic {
        let xml = format!(
            "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<ControlList Version=\"1\">\r\n<C Type=\"Document\" V=\"175\" U=\"{}\" Title=\"T\"><C Type=\"Program\" V=\"175\" U=\"{}\" Title=\"P\"><C Type=\"Page\" V=\"175\" U=\"{}\" Title=\"Heating\">{page}</C></C></C>\r\n</ControlList>\r\n",
            uid(1),
            uid(2),
            uid(3)
        );
        Logic::parse(xml.as_bytes()).unwrap()
    }

    /// Before: `Demand` drives `Pump.I1`. After: `Demand AND NOT Fault`
    /// through a new `Release` gate, and a new `Alarm` reads `Fault`.
    fn pair() -> (Logic, Logic) {
        let demand = c("Or", 10, "Demand", &[co("Q", 11, false, &[])]);
        let fault = c("Or", 20, "Fault", &[co("Q", 21, false, &[])]);
        let old = doc(demand.clone()
            + &fault
            + &c(
                "Or",
                40,
                "Pump",
                &[co("I1", 41, false, &[11]), co("Q", 42, false, &[])],
            ));
        let new = doc(demand
            + &fault
            + &c(
                "And",
                30,
                "Release",
                &[
                    co("I1", 31, false, &[11]),
                    co("I2", 32, true, &[21]),
                    co("Q", 33, false, &[]),
                ],
            )
            + &c(
                "Or",
                40,
                "Pump",
                &[co("I1", 41, false, &[33]), co("Q", 42, false, &[])],
            )
            + &c(
                "Or",
                50,
                "Alarm",
                &[co("I1", 51, false, &[21]), co("Q", 52, false, &[])],
            ));
        (old, new)
    }

    #[test]
    fn explains_a_new_gate_as_formula_and_headline() {
        let (a, b) = pair();
        let x = explain(&a, &b);
        let e = x
            .stories
            .iter()
            .flat_map(|s| &s.effects)
            .find(|e| e.target == "Pump.I1")
            .expect("Pump.I1 is an effect");
        assert_eq!(render(e.before.as_ref().unwrap(), "✖", 1), ["Demand.Q"]);
        assert_eq!(
            render(e.after.as_ref().unwrap(), "✚", 1),
            ["Release ✚ (AND)", "├─ Demand.Q", "└─ NOT Fault.Q"]
        );
        assert_eq!(e.summary.as_deref(), Some("now only if also: NOT Fault.Q"));
        // the new end block is its own effect, with no before
        let alarm = x
            .stories
            .iter()
            .flat_map(|s| &s.effects)
            .find(|e| e.target == "Alarm.I1")
            .expect("Alarm.I1 is an effect");
        assert!(alarm.before.is_none());
        assert_eq!(render(alarm.after.as_ref().unwrap(), "✚", 1), ["Fault.Q"]);
    }

    #[test]
    fn text_and_html_carry_the_story() {
        let (a, b) = pair();
        let x = explain(&a, &b);
        let t = text(&x).join("\n");
        assert!(t.contains("What it does"), "{t}");
        assert!(t.contains("⇒ now only if also: NOT Fault.Q"), "{t}");
        let lines = crate::logic::diff_logic(&a, &b);
        let h = crate::logic::story_html::html(&a, &b, &x, &lines, "old", "new");
        assert!(h.contains("<svg class=\"canvas\""), "no drawing");
        assert!(
            h.contains("class=\"b add fn\""),
            "new block not marked added"
        );
        assert!(h.contains("class=\"w del\""), "removed wire not drawn");
        assert!(h.contains("class=\"inv\""), "inverted input not marked");
    }

    #[test]
    fn an_unwired_inverted_input_is_a_constant_one() {
        let (a, _) = pair();
        // a new OR with one wired input and one inverted, unwired input:
        // always on, which the formula has to show
        let b = doc(c("Or", 10, "Demand", &[co("Q", 11, false, &[])])
            + &c("Or", 20, "Fault", &[co("Q", 21, false, &[])])
            + &c(
                "Or",
                30,
                "Release",
                &[
                    co("I1", 31, false, &[11]),
                    co("I2", 32, true, &[]),
                    // inverted with the default 1: reads as NOT 1
                    co("I3", 34, true, &[]).replace(" U=", " Def=\"1\" U="),
                    co("Q", 33, false, &[]),
                ],
            )
            + &c(
                "Or",
                40,
                "Pump",
                &[co("I1", 41, false, &[33]), co("Q", 42, false, &[])],
            ));
        let x = explain(&a, &b);
        let e = x
            .stories
            .iter()
            .flat_map(|s| &s.effects)
            .find(|e| e.target == "Pump.I1")
            .unwrap();
        assert_eq!(
            render(e.after.as_ref().unwrap(), "✚", 1),
            ["Release ✚ (OR)", "├─ Demand.Q", "├─ 1", "└─ NOT 1"]
        );
    }

    /// An existing `typ` gate whose `I1` gains a second wire from `Fault`.
    fn second_wire_on(typ: &str) -> Explained {
        let demand = c("Or", 10, "Demand", &[co("Q", 11, false, &[])]);
        let fault = c("Or", 20, "Fault", &[co("Q", 21, false, &[])]);
        let pump = |from: &[u32]| {
            c(
                typ,
                40,
                "Pump",
                &[co("I1", 41, false, from), co("Q", 42, false, &[])],
            )
        };
        let a = doc(demand.clone() + &fault + &pump(&[11]));
        let b = doc(demand + &fault + &pump(&[11, 21]));
        explain(&a, &b)
    }

    #[test]
    fn several_wires_into_an_and_input_are_anded() {
        let x = second_wire_on("And");
        let e = x
            .stories
            .iter()
            .flat_map(|s| &s.effects)
            .find(|e| e.target == "Pump.I1")
            .expect("Pump.I1 is an effect");
        let Some(Expr::Op {
            op,
            block: None,
            of,
        }) = &e.after
        else {
            panic!("not a join: {:?}", e.after);
        };
        assert_eq!((op.as_str(), of.len()), ("AND", 2));
        assert_eq!(e.summary.as_deref(), Some("now only if also: Fault.Q"));
    }

    #[test]
    fn several_wires_into_an_or_input_are_ored() {
        let x = second_wire_on("Or");
        let e = x
            .stories
            .iter()
            .flat_map(|s| &s.effects)
            .find(|e| e.target == "Pump.I1")
            .expect("Pump.I1 is an effect");
        let Some(Expr::Op {
            op, block: None, ..
        }) = &e.after
        else {
            panic!("not a join: {:?}", e.after);
        };
        assert_eq!(op, "OR");
    }

    #[test]
    fn short_brackets_a_join_under_not() {
        let leaf = |l: &str| Expr::Leaf { label: l.into() };
        let join = |op: &str, of: Vec<Expr>| Expr::Op {
            op: op.into(),
            block: None,
            of,
        };
        let and = join("AND", vec![leaf("a"), leaf("b")]);
        assert_eq!(short(&not(and.clone())), "NOT (a AND b)");
        assert_eq!(short(&join("OR", vec![and, leaf("c")])), "(a AND b) OR c");
        assert_eq!(short(&not(leaf("a"))), "NOT a");
    }

    #[test]
    fn no_change_no_story() {
        let (a, _) = pair();
        let x = explain(&a, &a);
        assert!(x.stories.is_empty() && x.settings.is_empty());
        assert!(text(&x).is_empty());
    }
}
