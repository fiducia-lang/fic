//! UPPAAL NTA → flat-system-1.5 XML serializer.

use std::fmt::Write;

use super::utap::{Location, LocationKind, Nta, Template, Transition};

/// Serialize an [`Nta`] to a UPPAAL flat-system-1.5 XML document.
pub fn serialize(nta: &Nta) -> String {
    let mut out = String::new();
    write_header(&mut out);
    write_global_declarations(&mut out, nta);
    for template in &nta.templates {
        write_template(&mut out, template);
    }
    write_system(&mut out, nta);
    out.push_str("</nta>\n");
    out
}

fn write_header(out: &mut String) {
    out.push_str(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE nta PUBLIC '-//Uppaal Team//DTD Flat System 1.5//EN' 'http://www.it.uu.se/research/group/darts/uppaal/flat-1_5.dtd'>
<nta>
"#,
    );
}

fn write_global_declarations(out: &mut String, nta: &Nta) {
    out.push_str("<declaration>");
    for line in &nta.global_declarations {
        out.push('\n');
        out.push_str(&escape_text(line));
    }
    if !nta.global_declarations.is_empty() {
        out.push('\n');
    }
    out.push_str("</declaration>\n");
}

fn write_template(out: &mut String, template: &Template) {
    let _ = writeln!(out, "<template>");
    let _ = writeln!(out, "<name>{}</name>", escape_text(&template.name));
    if !template.params.is_empty() {
        let params: Vec<String> = template.params.iter().map(ToString::to_string).collect();
        let _ = writeln!(
            out,
            "<parameter>{}</parameter>",
            escape_text(&params.join(", "))
        );
    }

    if !template.declarations.is_empty() {
        out.push_str("<declaration>");
        for line in &template.declarations {
            out.push('\n');
            out.push_str(&escape_text(line));
        }
        out.push('\n');
        out.push_str("</declaration>\n");
    }

    for loc in &template.locations {
        write_location(out, loc);
    }
    let _ = writeln!(out, "<init ref=\"{}\"/>", escape_attr(&template.init));
    for t in &template.transitions {
        write_transition(out, t);
    }
    let _ = writeln!(out, "</template>");
}

fn write_location(out: &mut String, loc: &Location) {
    let _ = writeln!(out, "<location id=\"{}\">", escape_attr(&loc.id));
    let _ = writeln!(out, "  <name>{}</name>", escape_text(&loc.name));
    if let Some(inv) = &loc.invariant {
        let _ = writeln!(
            out,
            "  <label kind=\"invariant\">{}</label>",
            escape_text(&inv.to_string())
        );
    }
    match loc.kind {
        LocationKind::Normal => {}
        LocationKind::Urgent => out.push_str("  <urgent/>\n"),
        LocationKind::Committed => out.push_str("  <committed/>\n"),
    }
    let _ = writeln!(out, "</location>");
}

fn write_transition(out: &mut String, t: &Transition) {
    let _ = writeln!(out, "<transition>");
    let _ = writeln!(
        out,
        "  <source ref=\"{}\"/><target ref=\"{}\"/>",
        escape_attr(&t.source),
        escape_attr(&t.target)
    );
    if let Some(g) = &t.guard {
        let _ = writeln!(out, "  <label kind=\"guard\">{}</label>", escape_text(g));
    }
    if let Some(s) = &t.sync {
        let _ = writeln!(
            out,
            "  <label kind=\"synchronisation\">{}</label>",
            escape_text(s)
        );
    }
    if let Some(u) = &t.update {
        let _ = writeln!(
            out,
            "  <label kind=\"assignment\">{}</label>",
            escape_text(u)
        );
    }
    let _ = writeln!(out, "</transition>");
}

fn write_system(out: &mut String, nta: &Nta) {
    out.push_str("<system>");
    for line in &nta.instances {
        out.push('\n');
        out.push_str(&escape_text(line));
    }
    if !nta.system_processes.is_empty() {
        out.push('\n');
        out.push_str("system ");
        out.push_str(&nta.system_processes.join(", "));
        out.push_str(";\n");
    }
    out.push_str("</system>\n");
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
        nta.global_declarations.push("chan p0_left;".to_string());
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
        nta.instances.push("phil0 = Phil0();".to_string());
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
        use crate::uppaal::utap::{BinOp, Declarator, Expr, Param, Type, TypeExpr};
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
        nta.global_declarations
            .push("int x = a < b && c > d;".to_string());
        let xml = serialize(&nta);
        assert!(xml.contains("a &lt; b"));
        assert!(xml.contains("&amp;&amp;"));
        assert!(xml.contains("c &gt; d"));
    }
}
