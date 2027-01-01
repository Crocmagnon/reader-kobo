use regex::Regex;
use std::fs;
use std::path::PathBuf;

// The regex crate is built with part of its Unicode tables, and most of the patterns written in
// the code are compiled only when their screen is used: a pattern needing more would panic there.
#[test]
fn every_regex_written_in_the_code_compiles() {
    let call = Regex::new(r##"Regex::new\(\s*r(?:#"(.*?)"#|"([^"]*)")"##).unwrap();
    let mut pending: Vec<PathBuf> = vec!["src".into(), "../plato/src".into()];
    let mut count = 0;
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
        } else if path.extension().is_some_and(|e| e == "rs") {
            for found in call.captures_iter(&fs::read_to_string(&path).unwrap()) {
                let pattern = found.get(1).or(found.get(2)).unwrap().as_str();
                if let Err(e) = Regex::new(pattern) {
                    panic!("{}: {e}", path.display());
                }
                count += 1;
            }
        }
    }
    assert!(count >= 10, "only {count} patterns found");
}
