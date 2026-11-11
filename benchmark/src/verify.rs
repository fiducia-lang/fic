//! `fire verify -o`'s report: a `verify <part>  key: value  ...` line per
//! part (`contracts`, `model`), its fields two spaces apart.

use std::collections::BTreeMap;
use std::fs;

pub type Report = BTreeMap<String, BTreeMap<String, String>>;

pub fn read(path: &str) -> Report {
    parse(&fs::read_to_string(path).unwrap_or_default())
}

fn parse(text: &str) -> Report {
    text.lines()
        .filter_map(|line| {
            let mut fields = line
                .strip_prefix("verify ")?
                .split("  ")
                .map(str::trim)
                .filter(|f| !f.is_empty());
            let part = fields.next()?.to_owned();
            let kv = fields
                .filter_map(|f| f.split_once(": "))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect();
            Some((part, kv))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_keeps_its_fields() {
        let r = parse(
            "noise\n\
             verify contracts  demo: datadiode  result: PASS  files: 3  functions: 9  goals: 110/110  assumed: 9  external: 6\n\
             verify model      demo: datadiode  result: SKIPPED (verifyta not found)\n",
        );
        assert_eq!(r["contracts"]["functions"], "9");
        assert_eq!(r["contracts"]["goals"], "110/110");
        assert_eq!(r["contracts"]["external"], "6");
        assert_eq!(r["model"]["result"], "SKIPPED (verifyta not found)");
    }
}
