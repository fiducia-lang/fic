//! UPPAAL NTA → flat-system-1.5 XML serializer.

use super::ir::Nta;

/// Serialize an [`Nta`] to a UPPAAL flat-system-1.5 XML document.
pub fn serialize(_nta: &Nta) -> String {
    // Stub: returns a minimal, well-formed empty NTA. The real
    // serializer lands once `lower::lower` produces real templates.
    String::from(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE nta PUBLIC '-//Uppaal Team//DTD Flat System 1.5//EN' 'http://www.it.uu.se/research/group/darts/uppaal/flat-1_5.dtd'>
<nta>
<declaration></declaration>
<system></system>
</nta>
"#,
    )
}
