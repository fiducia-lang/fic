//! UPPAAL NTA → flat-system-1.5 XML serializer.

use std::fmt::Write;

use super::ir::{Location, Nta, Template, Transition};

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
    if loc.urgent {
        out.push_str("  <urgent/>\n");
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
    if let Some(s) = &t.select {
        let _ = writeln!(out, "  <label kind=\"select\">{}</label>", escape_text(s));
    }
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
    fn select_label_precedes_guard_and_update() {
        let nta = Nta {
            global_declarations: vec![],
            templates: vec![Template {
                name: "K".into(),
                declarations: vec![],
                locations: vec![
                    Location {
                        id: "a".into(),
                        name: "A".into(),
                        urgent: true,
                    },
                    Location {
                        id: "b".into(),
                        name: "B".into(),
                        urgent: true,
                    },
                ],
                init: "a".into(),
                transitions: vec![Transition {
                    source: "a".into(),
                    target: "b".into(),
                    guard: Some("(sel_0 == 1 || sel_0 == 3)".into()),
                    sync: None,
                    update: Some("read_key(sel_0)".into()),
                    select: Some("sel_0 : int[1,3]".into()),
                }],
            }],
            instances: vec!["k = K();".into()],
            system_processes: vec!["k".into()],
        };
        let xml = serialize(&nta);
        // Urgency is per location, emitted right after the name.
        assert!(
            xml.contains("<name>A</name>\n  <urgent/>\n</location>"),
            "{xml}"
        );
        let select = xml
            .find("<label kind=\"select\">sel_0 : int[1,3]</label>")
            .unwrap();
        let guard = xml.find("<label kind=\"guard\">").unwrap();
        let update = xml
            .find("<label kind=\"assignment\">read_key(sel_0)</label>")
            .unwrap();
        assert!(select < guard && guard < update, "{xml}");
    }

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
            declarations: Vec::new(),
            locations: vec![Location {
                id: "phil0_init".to_string(),
                name: "Init".to_string(),
                urgent: true,
            }],
            init: "phil0_init".to_string(),
            transitions: Vec::new(),
        });
        nta.instances.push("phil0 = Phil0();".to_string());
        nta.system_processes.push("phil0".to_string());

        let xml = serialize(&nta);
        assert!(xml.contains("<name>Phil0</name>"));
        assert!(xml.contains("<location id=\"phil0_init\">"));
        assert!(xml.contains("<init ref=\"phil0_init\"/>"));
        assert!(xml.contains("phil0 = Phil0();"));
        assert!(xml.contains("system phil0;"));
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
