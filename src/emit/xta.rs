//! `--emit=xta`: the UPPAAL model, as the text verifyta reads or, with
//! `--layout`, laid out and written as the flat-system-1.5 XML the GUI
//! opens — the one container that carries coordinates.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::path::Path;

use anyhow::{Context, Result};

use crate::uppaal::xta::{Location, LocationKind, Nta, Template, Transition};

/// Write the model to `path`: textual XTA, or the laid-out XML.
pub fn write(nta: &Nta, path: &Path, layout: bool) -> Result<()> {
    let text = if layout {
        laid_out(nta)
    } else {
        nta.to_string()
    };
    std::fs::write(path, text).with_context(|| format!("Failed to write {}", path.display()))
}

/// The model laid out, as flat-system-1.5 XML.
pub fn laid_out(nta: &Nta) -> String {
    Xml(nta).to_string()
}

// ── Placement ────────────────────────────────────────────────────────────────

/// Horizontal distance between depths, vertical between branches.
const DX: i32 = 180;
const DY: i32 = 120;
/// Where the first location sits.
const ORIGIN: (i32, i32) = (100, 100);

/// Where each location of a template sits: x by depth from the initial
/// location, breadth first over the transitions, y by the order of
/// discovery within a depth. A PD's handler reads left to right, its
/// branches top to bottom; what no transition reaches sits past the end.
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

    /// A transition that goes back or stays: drawn through a nail below
    /// the row, so it does not overlap the forward chain.
    fn backward(&self, t: &Transition) -> bool {
        self.depth.get(t.target.as_str()) <= self.depth.get(t.source.as_str())
    }
}

// ── The XML ──────────────────────────────────────────────────────────────────

/// A network element in its XML form, with its coordinates.
struct Xml<'a, T>(&'a T);

/// A template's element with its placement.
struct Placed<'a, T>(&'a T, &'a Placement<'a>);

const HEADER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE nta PUBLIC '-//Uppaal Team//DTD Flat System 1.5//EN' 'http://www.it.uu.se/research/group/darts/uppaal/flat-1_5.dtd'>
<nta>
"#;

impl fmt::Display for Xml<'_, Nta> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let nta = self.0;
        f.write_str(HEADER)?;
        f.write_str("<declaration>")?;
        write_lines(f, &nta.global_declarations)?;
        if !nta.global_declarations.is_empty() {
            f.write_str("\n")?;
        }
        f.write_str("</declaration>\n")?;
        for template in &nta.templates {
            write!(f, "{}", Xml(template))?;
        }
        f.write_str("<system>")?;
        write_lines(f, &nta.instances)?;
        if !nta.system_processes.is_empty() {
            writeln!(f, "\nsystem {};", nta.system_processes.join(", "))?;
        }
        f.write_str("</system>\n</nta>\n")
    }
}

impl fmt::Display for Xml<'_, Template> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let template = self.0;
        let placement = Placement::of(template);
        writeln!(f, "<template>")?;
        writeln!(f, "<name>{}</name>", escape_text(&template.name))?;
        if !template.params.is_empty() {
            let params: Vec<String> = template.params.iter().map(ToString::to_string).collect();
            writeln!(
                f,
                "<parameter>{}</parameter>",
                escape_text(&params.join(", "))
            )?;
        }
        if !template.declarations.is_empty() {
            f.write_str("<declaration>")?;
            write_lines(f, &template.declarations)?;
            f.write_str("\n</declaration>\n")?;
        }
        for loc in &template.locations {
            write!(f, "{}", Placed(loc, &placement))?;
        }
        writeln!(f, "<init ref=\"{}\"/>", escape_attr(&template.init))?;
        for t in &template.transitions {
            write!(f, "{}", Placed(t, &placement))?;
        }
        writeln!(f, "</template>")
    }
}

impl fmt::Display for Placed<'_, Location> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let loc = self.0;
        let (x, y) = self.1.at(&loc.id);
        writeln!(
            f,
            "<location id=\"{}\" x=\"{x}\" y=\"{y}\">",
            escape_attr(&loc.id)
        )?;
        writeln!(
            f,
            "  <name x=\"{}\" y=\"{}\">{}</name>",
            x - 10,
            y - 34,
            escape_text(&loc.name)
        )?;
        if let Some(inv) = &loc.invariant {
            writeln!(
                f,
                "  <label kind=\"invariant\" x=\"{}\" y=\"{}\">{}</label>",
                x - 10,
                y + 18,
                escape_text(&inv.to_string())
            )?;
        }
        match loc.kind {
            LocationKind::Normal => {}
            LocationKind::Urgent => f.write_str("  <urgent/>\n")?,
            LocationKind::Committed => f.write_str("  <committed/>\n")?,
        }
        writeln!(f, "</location>")
    }
}

impl fmt::Display for Placed<'_, Transition> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let t = self.0;
        let (sx, sy) = self.1.at(&t.source);
        let (tx, ty) = self.1.at(&t.target);
        // Labels sit at the midpoint; a backward edge bends through a nail
        // below the row, and its labels move down with it.
        let nails: Vec<(i32, i32)> = if t.source == t.target {
            vec![(sx - 30, sy - 70), (sx + 30, sy - 70)]
        } else if self.1.backward(t) {
            vec![(i32::midpoint(sx, tx), sy.max(ty) + 90)]
        } else {
            Vec::new()
        };
        let (lx, ly) = match nails.as_slice() {
            [] => (i32::midpoint(sx, tx), i32::midpoint(sy, ty)),
            [nail] => *nail,
            [a, b, ..] => (i32::midpoint(a.0, b.0), a.1),
        };
        writeln!(f, "<transition>")?;
        writeln!(
            f,
            "  <source ref=\"{}\"/><target ref=\"{}\"/>",
            escape_attr(&t.source),
            escape_attr(&t.target)
        )?;
        let labels = [
            ("guard", &t.guard, -44),
            ("synchronisation", &t.sync, -28),
            ("assignment", &t.update, -12),
        ];
        for (kind, label, dy) in labels {
            if let Some(text) = label {
                writeln!(
                    f,
                    "  <label kind=\"{kind}\" x=\"{}\" y=\"{}\">{}</label>",
                    lx - 20,
                    ly + dy,
                    escape_text(text)
                )?;
            }
        }
        for (x, y) in nails {
            writeln!(f, "  <nail x=\"{x}\" y=\"{y}\"/>")?;
        }
        writeln!(f, "</transition>")
    }
}

/// Each item of a text block on its own line, escaped.
fn write_lines<T: fmt::Display>(f: &mut fmt::Formatter<'_>, lines: &[T]) -> fmt::Result {
    for line in lines {
        write!(f, "\n{}", escape_text(&line.to_string()))?;
    }
    Ok(())
}

/// XML-escape character data.
fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// XML-escape an attribute value (text escapes plus quote).
fn escape_attr(s: &str) -> String {
    escape_text(s).replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uppaal::xta::{BinOp, Declarator, Expr, Param, Type, TypeExpr};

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
                "<source ref=\"exit\"/><target ref=\"a\"/>\n  <nail x=\"460\" y=\"190\"/>"
            ),
            "{xml}"
        );
        assert!(
            xml.contains("<nail x=\"430\" y=\"30\"/>\n  <nail x=\"490\" y=\"30\"/>"),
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
        assert!(xml.contains("<location id=\"init\" x=\"100\" y=\"100\">\n  <name x=\"90\" y=\"66\">Init</name>\n  <committed/>\n</location>"), "{xml}");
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
            xml.contains("<label kind=\"invariant\" x=\"90\" y=\"118\">(count) &lt; (3)</label>\n  <urgent/>\n</location>"),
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
