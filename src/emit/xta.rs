//! `--emit=xta`: the UPPAAL model, as the text verifyta reads or, with
//! `--layout`, laid out as the flat-system-1.5 XML the GUI opens.
//!
//! The text is what the model prints of itself; the XML is the one
//! container that carries coordinates.

use std::collections::{HashMap, VecDeque};
use std::fmt::{self, Write as _};
use std::fs;
use std::io;
use std::path::Path;

use anyhow::{Context, Result};
use quick_xml::events::{BytesDecl, BytesText, Event};
use quick_xml::writer::ElementWriter;
use quick_xml::Writer;

use crate::verify::uppaal::xta::{Location, LocationKind, Nta, Template, Transition};

/// Write the model to `path`: textual XTA, or the laid-out XML.
pub fn write(nta: &Nta, path: &Path, layout: bool) -> Result<()> {
    let text = if layout {
        laid_out(nta)
    } else {
        nta.to_string()
    };
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir).with_context(|| format!("Failed to create {}", dir.display()))?;
    }
    fs::write(path, text).with_context(|| format!("Failed to write {}", path.display()))
}

/// The model laid out, as flat-system-1.5 XML.
pub fn laid_out(nta: &Nta) -> String {
    let mut w = Writer::new_with_indent(Vec::new(), b' ', 2);
    network(&mut w, nta).expect("writing to a Vec cannot fail");
    let mut xml = String::from_utf8(w.into_inner()).expect("quick-xml writes UTF-8");
    xml.push('\n');
    xml
}

/// Horizontal distance between depths, vertical between branches.
const DX: i32 = 180;
const DY: i32 = 120;
/// Where the first location sits.
const ORIGIN: (i32, i32) = (100, 100);

/// Where each location of a template sits: x by depth from the initial
/// location, breadth first over the transitions, y by the order of
/// discovery within a depth; what no transition reaches sits past the
/// last depth.
struct Placement<'a> {
    at: HashMap<&'a str, (i32, i32)>,
    depth: HashMap<&'a str, usize>,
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
        let mut rows: HashMap<usize, i32> = HashMap::new();
        let mut at = HashMap::new();
        for id in order {
            let d = depth[id];
            let row = rows.entry(d).or_insert(0);
            let x = ORIGIN.0 + DX * i32::try_from(d).unwrap_or(i32::MAX);
            at.insert(id, (x, ORIGIN.1 + DY * *row));
            *row += 1;
        }
        Placement { at, depth }
    }

    fn at(&self, id: &str) -> (i32, i32) {
        self.at.get(id).copied().unwrap_or(ORIGIN)
    }

    /// A transition to the same or a shallower depth.
    fn backward(&self, t: &Transition) -> bool {
        self.depth.get(t.target.as_str()) <= self.depth.get(t.source.as_str())
    }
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
        for tr in &t.transitions {
            transition(w, tr, &placement)?;
        }
        Ok(())
    })?;
    Ok(())
}

fn location(w: &mut Xml, loc: &Location, placement: &Placement<'_>) -> io::Result<()> {
    let (x, y) = placement.at(&loc.id);
    placed(w, "location", &[("id", &loc.id)], (x, y)).write_inner_content(|w| {
        placed(w, "name", &[], (x - 10, y - 34)).write_text_content(BytesText::new(&loc.name))?;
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

fn transition(w: &mut Xml, t: &Transition, placement: &Placement<'_>) -> io::Result<()> {
    let (sx, sy) = placement.at(&t.source);
    let (tx, ty) = placement.at(&t.target);
    // A backward edge bends through a nail below the row, a self-loop
    // through two above; labels sit on the nail, else at the midpoint.
    let nails: Vec<(i32, i32)> = if t.source == t.target {
        vec![(sx - 30, sy - 70), (sx + 30, sy - 70)]
    } else if placement.backward(t) {
        vec![(i32::midpoint(sx, tx), sy.max(ty) + 90)]
    } else {
        Vec::new()
    };
    let (lx, ly) = match nails.as_slice() {
        [] => (i32::midpoint(sx, tx), i32::midpoint(sy, ty)),
        [nail] => *nail,
        [a, b, ..] => (i32::midpoint(a.0, b.0), a.1),
    };
    w.create_element("transition").write_inner_content(|w| {
        w.create_element("source")
            .with_attribute(("ref", t.source.as_str()))
            .write_empty()?;
        w.create_element("target")
            .with_attribute(("ref", t.target.as_str()))
            .write_empty()?;
        let labels = [
            ("guard", &t.guard, -44),
            ("synchronisation", &t.sync, -28),
            ("assignment", &t.update, -12),
        ];
        for (kind, label, dy) in labels {
            if let Some(label) = label {
                placed(w, "label", &[("kind", kind)], (lx - 20, ly + dy))
                    .write_text_content(BytesText::new(label))?;
            }
        }
        for nail in nails {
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
    use crate::verify::uppaal::xta::{BinOp, Declarator, Expr, Param, Type, TypeExpr};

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
        let xml = laid_out(&Nta {
            templates: vec![template],
            ..Nta::default()
        });
        assert!(
            xml.contains(
                "<source ref=\"exit\"/>\n      <target ref=\"a\"/>\n      <nail x=\"460\" y=\"190\"/>"
            ),
            "{xml}"
        );
        assert!(
            xml.contains("<nail x=\"430\" y=\"30\"/>\n      <nail x=\"490\" y=\"30\"/>"),
            "{xml}"
        );
        assert!(
            xml.contains("<label kind=\"assignment\" x=\"440\" y=\"18\">tick()</label>"),
            "{xml}"
        );
    }

    #[test]
    fn every_location_and_name_carries_coordinates() {
        let xml = laid_out(&Nta {
            templates: vec![handler()],
            ..Nta::default()
        });
        assert!(xml.contains("<location id=\"init\" x=\"100\" y=\"100\">\n      <name x=\"90\" y=\"66\">Init</name>\n      <committed/>\n    </location>"), "{xml}");
        assert_eq!(xml.matches("<location id=").count(), 5);
        assert_eq!(xml.matches("<name x=").count(), 5);
    }

    #[test]
    fn empty_nta_is_valid() {
        let xml = laid_out(&Nta::default());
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
        let xml = laid_out(&nta);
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
        let xml = laid_out(&nta);
        assert!(xml.contains("a &lt; b &amp;&amp; c &gt; d"), "{xml}");
    }
}
