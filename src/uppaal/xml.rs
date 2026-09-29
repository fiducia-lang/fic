//! The flat-system-1.5 XML printer: each element of the network as [`Xml`],
//! whose [`fmt::Display`] is its XML element. The text inside is what the
//! `xta` types print.

use std::fmt;

use super::xta::{Location, LocationKind, Nta, Template, Transition};

/// Serialize an [`Nta`] to a UPPAAL flat-system-1.5 XML document.
pub fn serialize(nta: &Nta) -> String {
    Xml(nta).to_string()
}

/// A network element in its XML form.
struct Xml<'a, T>(&'a T);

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
            write!(f, "{}", Xml(loc))?;
        }
        writeln!(f, "<init ref=\"{}\"/>", escape_attr(&template.init))?;
        for t in &template.transitions {
            write!(f, "{}", Xml(t))?;
        }
        writeln!(f, "</template>")
    }
}

impl fmt::Display for Xml<'_, Location> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let loc = self.0;
        writeln!(f, "<location id=\"{}\">", escape_attr(&loc.id))?;
        writeln!(f, "  <name>{}</name>", escape_text(&loc.name))?;
        if let Some(inv) = &loc.invariant {
            writeln!(
                f,
                "  <label kind=\"invariant\">{}</label>",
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

impl fmt::Display for Xml<'_, Transition> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let t = self.0;
        writeln!(f, "<transition>")?;
        writeln!(
            f,
            "  <source ref=\"{}\"/><target ref=\"{}\"/>",
            escape_attr(&t.source),
            escape_attr(&t.target)
        )?;
        if let Some(g) = &t.guard {
            writeln!(f, "  <label kind=\"guard\">{}</label>", escape_text(g))?;
        }
        if let Some(s) = &t.sync {
            writeln!(
                f,
                "  <label kind=\"synchronisation\">{}</label>",
                escape_text(s)
            )?;
        }
        if let Some(u) = &t.update {
            writeln!(f, "  <label kind=\"assignment\">{}</label>", escape_text(u))?;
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
    use super::super::xta::{Expr, GlobalDecl, Instantiation, Type, TypeExpr, VarDecl};
    use super::*;

    #[test]
    fn empty_nta_is_valid() {
        let nta = Nta::default();
        let xml = serialize(&nta);
        assert!(xml.contains("<nta>"));
        assert!(xml.contains("</nta>"));
        assert!(xml.contains("<declaration></declaration>"));
        assert!(xml.contains("<system>"));
    }

    #[test]
    fn channel_global_declaration_appears() {
        let mut nta = Nta::default();
        nta.global_declarations
            .push(GlobalDecl::Var(VarDecl::single(
                TypeExpr::plain(Type::Chan),
                "p0_left",
                None,
            )));
        let xml = serialize(&nta);
        assert!(xml.contains("chan p0_left;"));
    }

    #[test]
    fn template_init_and_location_emitted() {
        let mut nta = Nta::default();
        nta.templates.push(Template {
            name: "Phil0".to_string(),
            params: Vec::new(),
            declarations: Vec::new(),
            locations: vec![Location {
                id: "phil0_init".to_string(),
                name: "Init".to_string(),
                invariant: None,
                kind: LocationKind::Normal,
            }],
            init: "phil0_init".to_string(),
            transitions: Vec::new(),
        });
        nta.instances.push(Instantiation {
            name: "phil0".to_string(),
            params: Vec::new(),
            template: "Phil0".to_string(),
            args: Vec::new(),
        });
        nta.system_processes.push("phil0".to_string());

        let xml = serialize(&nta);
        assert!(xml.contains("<name>Phil0</name>"));
        assert!(xml.contains("<location id=\"phil0_init\">"));
        assert!(!xml.contains("<committed/>"));
        assert!(xml.contains("<init ref=\"phil0_init\"/>"));
        assert!(xml.contains("phil0 = Phil0();"));
        assert!(xml.contains("system phil0;"));
    }

    #[test]
    fn parameters_invariant_and_urgency_reach_the_xml() {
        use crate::uppaal::xta::{BinOp, Declarator, Expr, Param, Type, TypeExpr};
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
        let xml = serialize(&nta);
        assert!(
            xml.contains("<parameter>int &amp;count, const int id</parameter>"),
            "{xml}"
        );
        assert!(
            xml.contains("<name>Busy</name>\n  <label kind=\"invariant\">(count) &lt; (3)</label>\n  <urgent/>\n</location>"),
            "{xml}"
        );
    }

    #[test]
    fn committed_location_carries_the_element() {
        let mut nta = Nta::default();
        nta.templates.push(Template {
            name: "Boot".to_string(),
            params: Vec::new(),
            declarations: Vec::new(),
            locations: vec![Location {
                id: "boot_0".to_string(),
                name: "Init".to_string(),
                invariant: None,
                kind: LocationKind::Committed,
            }],
            init: "boot_0".to_string(),
            transitions: Vec::new(),
        });
        let xml = serialize(&nta);
        assert!(xml.contains("<name>Init</name>\n  <committed/>\n</location>"));
    }

    #[test]
    fn xml_text_is_escaped() {
        let mut nta = Nta::default();
        // Verbatim, so the test pins the escaping and not the expression
        // printer's parenthesisation.
        nta.global_declarations
            .push(GlobalDecl::Var(VarDecl::single(
                TypeExpr::plain(Type::Int),
                "x",
                Some(Expr::Verbatim("a < b && c > d".to_string())),
            )));
        let xml = serialize(&nta);
        assert!(xml.contains("a &lt; b"));
        assert!(xml.contains("&amp;&amp;"));
        assert!(xml.contains("c &gt; d"));
    }
}
