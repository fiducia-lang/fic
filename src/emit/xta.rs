//! `--emit=xta`: the UPPAAL model, as the text verifyta reads or, with
//! `--pretty`, pretty-printed as the flat-system-1.5 XML the GUI opens.
//!
//! The text is what the model prints of itself; the XML is the one
//! container that carries coordinates.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::{self, Write as _};
use std::fs;
use std::io;
use std::path::Path;

use anyhow::{Context, Result};
use quick_xml::events::{BytesDecl, BytesText, Event};
use quick_xml::writer::ElementWriter;
use quick_xml::Writer;

use crate::xta_backend::xta::{Location, LocationKind, Nta, Template, Transition};

/// Write the model to `path`: textual XTA, or the pretty-printed XML.
pub fn write(nta: &Nta, path: &Path, pretty: bool) -> Result<()> {
    let text = if pretty { pprint(nta) } else { nta.to_string() };
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir).with_context(|| format!("Failed to create {}", dir.display()))?;
    }
    fs::write(path, text).with_context(|| format!("Failed to write {}", path.display()))
}

/// The model pretty-printed as flat-system-1.5 XML.
pub fn pprint(nta: &Nta) -> String {
    let mut w = Writer::new_with_indent(Vec::new(), b' ', 2);
    network(&mut w, nta).expect("writing to a Vec cannot fail");
    let mut xml = String::from_utf8(w.into_inner()).expect("quick-xml writes UTF-8");
    xml.push('\n');
    xml
}

/// Horizontal distance between depths at least, vertical between branches.
const DX: i32 = 180;
const DY: i32 = 120;
/// What the GUI's label font takes per character, and per line.
const CHAR_W: i32 = 7;
const LINE_H: i32 = 16;
/// Clear space kept on both sides of a label.
const MARGIN: i32 = 60;
/// How far a self-loop reaches up, and how far apart the loops of one
/// location sit side by side: wide enough for their labels.
const LOOP_H: i32 = 70;
const LOOP_W: i32 = 220;
/// Where the first location sits.
const ORIGIN: (i32, i32) = (100, 100);

/// The width the labels of a transition take.
fn label_width(t: &Transition) -> i32 {
    [&t.guard, &t.sync, &t.update]
        .into_iter()
        .flatten()
        .map(|l| CHAR_W * i32::try_from(l.chars().count()).unwrap_or(i32::MAX / CHAR_W))
        .max()
        .unwrap_or(0)
}

/// How many labels a transition carries.
fn label_count(t: &Transition) -> i32 {
    [&t.guard, &t.sync, &t.update]
        .into_iter()
        .flatten()
        .count()
        .try_into()
        .unwrap_or(0)
}

/// Where each location of a template sits: x by depth from the initial
/// location, breadth first over the transitions, y by the order of
/// discovery within a depth; what no transition reaches sits past the
/// last depth. A depth is as far from the next as its widest label
/// needs, so the labels of one row never meet.
struct Placement<'a> {
    at: HashMap<&'a str, (i32, i32)>,
    depth: HashMap<&'a str, usize>,
    /// The locations with a self-loop, whose name moves out of its way.
    looped: HashSet<&'a str>,
}

impl<'a> Placement<'a> {
    fn of(template: &'a Template) -> Self {
        let mut out: HashMap<&str, Vec<&str>> = HashMap::new();
        for t in &template.transitions {
            out.entry(&t.source).or_default().push(&t.target);
        }
        let mut depth: HashMap<&str, usize> = HashMap::new();
        let mut order: Vec<&str> = Vec::new();
        let mut queue = VecDeque::new();
        if template.locations.iter().any(|l| l.id == template.init) {
            depth.insert(&template.init, 0);
            queue.push_back(template.init.as_str());
        }
        while let Some(id) = queue.pop_front() {
            order.push(id);
            for next in out.get(id).into_iter().flatten() {
                if !depth.contains_key(next) {
                    depth.insert(next, depth[id] + 1);
                    queue.push_back(next);
                }
            }
        }
        let beyond = depth.values().max().map_or(0, |d| d + 1);
        for loc in &template.locations {
            if !depth.contains_key(loc.id.as_str()) {
                depth.insert(&loc.id, beyond);
                order.push(&loc.id);
            }
        }
        // The loops above the first row need room to hang, and to the
        // left of the first column to fan out.
        let mut loops: HashMap<&str, i32> = HashMap::new();
        for t in template.transitions.iter().filter(|t| t.source == t.target) {
            *loops.entry(&t.source).or_default() += 1;
        }
        let widest = loops.values().max().copied().unwrap_or(0);
        let top = ORIGIN.1 + if widest > 0 { 80 } else { 0 };
        let mut gap = vec![DX; beyond + 1];
        for t in &template.transitions {
            let (Some(&from), Some(&to)) =
                (depth.get(t.source.as_str()), depth.get(t.target.as_str()))
            else {
                continue;
            };
            if to > from {
                gap[from] = gap[from].max(label_width(t) + 2 * MARGIN);
            }
        }
        let left = ORIGIN.0 + (widest - 1).max(0) * LOOP_W / 2;
        let mut column = vec![left; beyond + 1];
        for d in 1..column.len() {
            column[d] = column[d - 1] + gap[d - 1];
        }
        let mut rows: HashMap<usize, i32> = HashMap::new();
        let mut at = HashMap::new();
        for id in order {
            let d = depth[id];
            let row = rows.entry(d).or_insert(0);
            at.insert(id, (column[d], top + DY * *row));
            *row += 1;
        }
        let looped = loops.keys().copied().collect();
        Placement { at, depth, looped }
    }

    fn at(&self, id: &str) -> (i32, i32) {
        self.at.get(id).copied().unwrap_or(ORIGIN)
    }

    /// A transition to the same or a shallower depth.
    fn backward(&self, t: &Transition) -> bool {
        self.depth.get(t.target.as_str()) <= self.depth.get(t.source.as_str())
    }

    /// How many depths a backward transition climbs back.
    fn span(&self, t: &Transition) -> i32 {
        let of = |id: &str| self.depth.get(id).copied().unwrap_or(0);
        i32::try_from(of(&t.source).saturating_sub(of(&t.target))).unwrap_or(0)
    }
}

/// Where a transition runs: the nails it bends through, and where its
/// labels go (the nail or midpoint, and whether they hang below it).
struct Route {
    nails: Vec<(i32, i32)>,
    anchor: (i32, i32),
    below: bool,
}

type Xml = Writer<Vec<u8>>;

const DOCTYPE: &str = "nta PUBLIC '-//Uppaal Team//DTD Flat System 1.5//EN' \
    'http://www.it.uu.se/research/group/darts/uppaal/flat-1_5.dtd'";

/// The network: global declarations, templates, system.
fn network(w: &mut Xml, nta: &Nta) -> io::Result<()> {
    w.write_event(Event::Decl(BytesDecl::new("1.0", Some("utf-8"), None)))?;
    w.write_event(Event::DocType(BytesText::from_escaped(DOCTYPE)))?;
    w.create_element("nta").write_inner_content(|w| {
        text(w, "declaration", &lines(&nta.global_declarations))?;
        for t in &nta.templates {
            template(w, t)?;
        }
        let mut system = lines(&nta.instances);
        if !nta.system_processes.is_empty() {
            let _ = writeln!(system, "\nsystem {};", nta.system_processes.join(", "));
        }
        text(w, "system", &system)
    })?;
    Ok(())
}

fn template(w: &mut Xml, t: &Template) -> io::Result<()> {
    let placement = Placement::of(t);
    w.create_element("template").write_inner_content(|w| {
        text(w, "name", &t.name)?;
        if !t.params.is_empty() {
            let params: Vec<String> = t.params.iter().map(ToString::to_string).collect();
            text(w, "parameter", &params.join(", "))?;
        }
        if !t.declarations.is_empty() {
            text(w, "declaration", &lines(&t.declarations))?;
        }
        for loc in &t.locations {
            location(w, loc, &placement)?;
        }
        w.create_element("init")
            .with_attribute(("ref", t.init.as_str()))
            .write_empty()?;
        let mut seen: HashMap<(&str, &str), usize> = HashMap::new();
        let mut group: HashMap<(&str, &str), usize> = HashMap::new();
        for tr in &t.transitions {
            *group.entry((&tr.source, &tr.target)).or_default() += 1;
        }
        for tr in &t.transitions {
            let key = (tr.source.as_str(), tr.target.as_str());
            let nth = seen.entry(key).or_default();
            transition(w, tr, &placement, (*nth, group[&key]))?;
            *nth += 1;
        }
        Ok(())
    })?;
    Ok(())
}

fn location(w: &mut Xml, loc: &Location, placement: &Placement<'_>) -> io::Result<()> {
    let (x, y) = placement.at(&loc.id);
    let name = if placement.looped.contains(loc.id.as_str()) {
        (x - 10, y + 36)
    } else {
        (x - 10, y - 34)
    };
    placed(w, "location", &[("id", &loc.id)], (x, y)).write_inner_content(|w| {
        placed(w, "name", &[], name).write_text_content(BytesText::new(&loc.name))?;
        if let Some(inv) = &loc.invariant {
            placed(w, "label", &[("kind", "invariant")], (x - 10, y + 18))
                .write_text_content(BytesText::new(&inv.to_string()))?;
        }
        match loc.kind {
            LocationKind::Normal => {}
            LocationKind::Urgent => _ = w.create_element("urgent").write_empty()?,
            LocationKind::Committed => _ = w.create_element("committed").write_empty()?,
        }
        Ok(())
    })?;
    Ok(())
}

/// Route one transition, the `nth` of the `of` that share its ends. Each
/// of them gets a nail of its own, or they would be one line with the
/// labels written over each other.
fn route(t: &Transition, placement: &Placement<'_>, nth: usize, of: usize) -> Route {
    let (sx, sy) = placement.at(&t.source);
    let (tx, ty) = placement.at(&t.target);
    let (mx, my) = (i32::midpoint(sx, tx), i32::midpoint(sy, ty));
    let rank = i32::try_from(nth).unwrap_or(0);
    let fan = i32::try_from(of).unwrap_or(1) - 1;
    if t.source == t.target {
        // The loops of a location fan out above it, side by side.
        let cx = sx + (2 * rank - fan) * LOOP_W / 2;
        let far = sy - LOOP_H;
        Route {
            nails: vec![(cx - 30, far), (cx + 30, far)],
            anchor: (cx, far),
            below: false,
        }
    } else if placement.backward(t) {
        // Down, across beneath the row, up: it never crosses the edges
        // of the row, and nests outward the further it climbs back.
        let low = sy.max(ty) + 50 + 30 * placement.span(t) + 60 * rank;
        Route {
            nails: vec![(sx, low), (tx, low)],
            anchor: (mx, low),
            below: true,
        }
    } else if fan == 0 {
        Route {
            nails: Vec::new(),
            anchor: (mx, my),
            below: false,
        }
    } else {
        // Fan out around the straight line: the first above, the last below.
        let off = (2 * rank - fan) * 35;
        Route {
            nails: vec![(mx, my + off)],
            anchor: (mx, my + off),
            below: off > 0,
        }
    }
}

fn transition(
    w: &mut Xml,
    t: &Transition,
    placement: &Placement<'_>,
    (nth, of): (usize, usize),
) -> io::Result<()> {
    let route = route(t, placement, nth, of);
    let width = label_width(t);
    let height = LINE_H * label_count(t);
    // Labels are centred on the anchor, above it or below.
    let lx = route.anchor.0 - width / 2;
    let top = if route.below {
        route.anchor.1 + 6
    } else {
        route.anchor.1 - 6 - height
    };
    w.create_element("transition").write_inner_content(|w| {
        w.create_element("source")
            .with_attribute(("ref", t.source.as_str()))
            .write_empty()?;
        w.create_element("target")
            .with_attribute(("ref", t.target.as_str()))
            .write_empty()?;
        let labels = [
            ("select", &t.select),
            ("guard", &t.guard),
            ("synchronisation", &t.sync),
            ("assignment", &t.update),
        ];
        let mut line = 0;
        for (kind, label) in labels {
            if let Some(label) = label {
                placed(w, "label", &[("kind", kind)], (lx, top + LINE_H * line))
                    .write_text_content(BytesText::new(label))?;
                line += 1;
            }
        }
        for nail in route.nails {
            placed(w, "nail", &[], nail).write_empty()?;
        }
        Ok(())
    })?;
    Ok(())
}

/// `<tag>text</tag>`.
fn text(w: &mut Xml, tag: &str, content: &str) -> io::Result<()> {
    w.create_element(tag)
        .write_text_content(BytesText::new(content))?;
    Ok(())
}

/// An element the GUI places: its attributes, then `x` and `y`.
fn placed<'a>(
    w: &'a mut Xml,
    tag: &'a str,
    attrs: &[(&str, &str)],
    (x, y): (i32, i32),
) -> ElementWriter<'a, Vec<u8>> {
    w.create_element(tag)
        .with_attributes(attrs.iter().copied())
        .with_attribute(("x", x.to_string().as_str()))
        .with_attribute(("y", y.to_string().as_str()))
}

/// A text block, one item per line.
fn lines<T: fmt::Display>(items: &[T]) -> String {
    let mut s = String::new();
    for item in items {
        let _ = write!(s, "\n{item}");
    }
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xta_backend::xta::{BinOp, Declarator, Expr, Param, Type, TypeExpr};

    fn location(id: &str, name: &str, kind: LocationKind) -> Location {
        Location {
            id: id.to_string(),
            name: name.to_string(),
            invariant: None,
            kind,
        }
    }

    fn edge(source: &str, target: &str) -> Transition {
        Transition {
            source: source.to_string(),
            target: target.to_string(),
            ..Transition::default()
        }
    }

    /// `Init -> A -> B -> Exit`, with a branch `A -> C` and the exit
    /// rejoining `A`: a chain, one branch below it, one backward edge.
    fn handler() -> Template {
        Template {
            name: "Pd".to_string(),
            params: Vec::new(),
            declarations: Vec::new(),
            locations: vec![
                location("init", "Init", LocationKind::Committed),
                location("a", "A", LocationKind::Normal),
                location("b", "B", LocationKind::Normal),
                location("c", "C", LocationKind::Normal),
                location("exit", "Exit", LocationKind::Normal),
            ],
            init: "init".to_string(),
            transitions: vec![
                edge("init", "a"),
                edge("a", "b"),
                edge("a", "c"),
                edge("b", "exit"),
                edge("exit", "a"),
            ],
        }
    }

    #[test]
    fn depth_gives_x_and_branches_give_y() {
        let template = handler();
        let p = Placement::of(&template);
        assert_eq!(p.at("init"), (100, 100));
        assert_eq!(p.at("a"), (280, 100));
        assert_eq!(p.at("b"), (460, 100));
        assert_eq!(p.at("c"), (460, 220));
        assert_eq!(p.at("exit"), (640, 100));
        assert!(p.backward(&edge("exit", "a")));
        assert!(!p.backward(&edge("a", "b")));
    }

    #[test]
    fn unreached_locations_sit_past_the_end() {
        let mut template = handler();
        template
            .locations
            .push(location("lost", "Lost", LocationKind::Normal));
        let p = Placement::of(&template);
        assert_eq!(p.at("lost"), (820, 100));
    }

    #[test]
    fn backward_edges_bend_through_a_nail_and_self_loops_through_two() {
        let mut template = handler();
        template.transitions.push(Transition {
            source: "b".to_string(),
            target: "b".to_string(),
            update: Some("tick()".to_string()),
            ..Transition::default()
        });
        let xml = pprint(&Nta {
            templates: vec![template],
            ..Nta::default()
        });
        assert!(
            xml.contains(
                "<source ref=\"exit\"/>\n      <target ref=\"a\"/>\n      <nail x=\"640\" y=\"290\"/>\n      <nail x=\"280\" y=\"290\"/>"
            ),
            "{xml}"
        );
        assert!(
            xml.contains("<nail x=\"430\" y=\"110\"/>\n      <nail x=\"490\" y=\"110\"/>"),
            "{xml}"
        );
        assert!(
            xml.contains("<label kind=\"assignment\" x=\"439\" y=\"88\">tick()</label>"),
            "{xml}"
        );
    }

    #[test]
    fn parallel_edges_and_loops_each_get_a_route_of_their_own() {
        let mut template = handler();
        let guarded = |guard: &str| Transition {
            guard: Some(guard.to_string()),
            ..edge("b", "exit")
        };
        template.transitions.push(guarded("x < 1"));
        template.transitions.push(Transition {
            sync: Some("tick!".to_string()),
            ..edge("c", "c")
        });
        template.transitions.push(Transition {
            sync: Some("tock!".to_string()),
            ..edge("c", "c")
        });
        let xml = pprint(&Nta {
            templates: vec![template],
            ..Nta::default()
        });
        // b -> exit twice: one nail above the straight line, one below.
        assert_eq!(
            xml.matches("<nail x=\"660\" y=\"145\"/>").count(),
            1,
            "{xml}"
        );
        assert_eq!(
            xml.matches("<nail x=\"660\" y=\"215\"/>").count(),
            1,
            "{xml}"
        );
        // The two loops at c sit side by side, not on top of each other.
        assert!(xml.contains("<nail x=\"430\" y=\"230\"/>"), "{xml}");
        assert!(xml.contains("<nail x=\"710\" y=\"230\"/>"), "{xml}");
    }

    #[test]
    fn a_wide_label_pushes_the_next_depth_out() {
        let mut template = handler();
        template.transitions[1].guard = Some("g".repeat(40));
        let p = Placement::of(&template);
        // 40 characters, a margin each side: 280 + 60 + 60 > 180.
        assert_eq!(p.at("b"), (100 + 180 + 400, 100));
    }

    #[test]
    fn every_location_and_name_carries_coordinates() {
        let xml = pprint(&Nta {
            templates: vec![handler()],
            ..Nta::default()
        });
        assert!(xml.contains("<location id=\"init\" x=\"100\" y=\"100\">\n      <name x=\"90\" y=\"66\">Init</name>\n      <committed/>\n    </location>"), "{xml}");
        assert_eq!(xml.matches("<location id=").count(), 5);
        assert_eq!(xml.matches("<name x=").count(), 5);
    }

    #[test]
    fn empty_nta_is_valid() {
        let xml = pprint(&Nta::default());
        assert!(xml.contains("<nta>"));
        assert!(xml.contains("</nta>"));
        assert!(xml.contains("<declaration></declaration>"));
        assert!(xml.contains("<system>"));
    }

    #[test]
    fn parameters_invariant_and_urgency_reach_the_xml() {
        let mut nta = Nta::default();
        nta.templates.push(Template {
            name: "Worker".to_string(),
            params: vec![
                Param {
                    ty: TypeExpr::plain(Type::Int),
                    by_ref: true,
                    decl: Declarator::scalar("count"),
                },
                Param {
                    ty: TypeExpr::constant(Type::Int),
                    by_ref: false,
                    decl: Declarator::scalar("id"),
                },
            ],
            declarations: Vec::new(),
            locations: vec![Location {
                id: "w_0".to_string(),
                name: "Busy".to_string(),
                invariant: Some(Expr::binary(BinOp::Lt, Expr::ident("count"), Expr::Int(3))),
                kind: LocationKind::Urgent,
            }],
            init: "w_0".to_string(),
            transitions: Vec::new(),
        });
        let xml = pprint(&nta);
        assert!(
            xml.contains("<parameter>int &amp;count, const int id</parameter>"),
            "{xml}"
        );
        assert!(
            xml.contains("<label kind=\"invariant\" x=\"90\" y=\"118\">(count) &lt; (3)</label>\n      <urgent/>\n    </location>"),
            "{xml}"
        );
    }

    #[test]
    fn xml_text_is_escaped() {
        let mut nta = Nta::default();
        nta.templates.push(Template {
            name: "T".to_string(),
            params: Vec::new(),
            declarations: Vec::new(),
            locations: vec![location("t0", "S", LocationKind::Normal)],
            init: "t0".to_string(),
            transitions: vec![Transition {
                source: "t0".to_string(),
                target: "t0".to_string(),
                guard: Some("a < b && c > d".to_string()),
                ..Transition::default()
            }],
        });
        let xml = pprint(&nta);
        assert!(xml.contains("a &lt; b &amp;&amp; c &gt; d"), "{xml}");
    }
}
