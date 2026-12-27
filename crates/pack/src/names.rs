//! The program and its script know each other's functions by name. `wasm-bindgen` makes these names out of what
//! the functions do and of digests: they are long, hardly get smaller when they are packed, and stand in both
//! files. Here each of them gets a few letters.

use std::collections::{HashMap, HashSet};

use walrus::{Module, passes};

/// Comes in the script before everything that it takes from the program.
const PROGRAM: &str = "wasm.";

/// The new names of what the program offers begin with this, so they can be told from all others.
const MARK: char = '$';

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("the script does not have what the program calls {0}")]
pub struct Missing(String);

/// The next name: `a` to `z`, `A` to `Z`, then two letters, and so on.
fn short(number: usize) -> String {
    const LETTERS: &[u8; 52] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let (rest, last) = (number / LETTERS.len(), number % LETTERS.len());
    let mut name = if rest == 0 {
        String::new()
    } else {
        short(rest - 1)
    };
    name.push(char::from(LETTERS[last]));
    name
}

fn is_letter(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || letter == '_' || letter == '$'
}

/// Each word of a script, with everything between the one before and this one.
fn words(script: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = script;
    std::iter::from_fn(move || {
        let (between, word) = rest.split_at(rest.find(is_letter)?);
        let end = word.find(|letter| !is_letter(letter));
        let (word, after) = word.split_at(end.unwrap_or(word.len()));
        rest = after;
        Some((between, word))
    })
}

/// Gives everything that the script and the program have from each other a short name, in both of them.
pub fn shorten(script: &str, program: &mut Module) -> Result<String, Missing> {
    let mut modules = HashMap::new();
    let mut imports = HashMap::new();
    for import in program.imports.iter_mut() {
        let next = short(modules.len());
        let module = modules.entry(import.module.clone()).or_insert(next);
        import.module.clone_from(module);
        let name = short(imports.len());
        imports.insert(std::mem::replace(&mut import.name, name.clone()), name);
    }
    let mut exports = HashMap::new();
    for export in program.exports.iter_mut() {
        let name = format!("{MARK}{}", short(exports.len()));
        exports.insert(std::mem::replace(&mut export.name, name.clone()), name);
    }

    let mut renamed = String::with_capacity(script.len());
    let mut end = 0;
    for (between, word) in words(script) {
        end += between.len() + word.len();
        renamed += between;
        let new = if renamed.ends_with(PROGRAM) {
            exports.get(word)
        } else {
            imports.get(word)
        };
        renamed += new.map_or(word, String::as_str);
    }
    renamed += &script[end..];

    for (old, new) in &modules {
        let old = format!("{old:?}: ");
        if !renamed.contains(&old) {
            return Err(Missing(old));
        }
        renamed = renamed.replace(&old, &format!("{new}: "));
    }
    let known: HashSet<&str> = words(script).map(|(_, word)| word).collect();
    match imports.keys().find(|name| !known.contains(name.as_str())) {
        Some(name) => Err(Missing(name.clone())),
        None => Ok(renamed),
    }
}

/// Takes out what the program offers and its finished script does not ask for, and whatever only that needs.
pub fn drop_unused(script: &str, program: &mut Module) {
    let asked: HashSet<&str> = words(script)
        .filter(|(between, word)| between.ends_with('.') && word.starts_with(MARK))
        .map(|(_, word)| word)
        .collect();
    let unused: Vec<_> = program
        .exports
        .iter()
        .filter(|export| !asked.contains(export.name.as_str()))
        .map(|export| export.id())
        .collect();
    for export in unused {
        program.exports.delete(export);
    }
    passes::gc::run(program);
}

#[cfg(test)]
mod tests {
    use walrus::{FunctionBuilder, FunctionId};

    use super::*;

    const SCRIPT: &str = r#"
        const import0 = {
            __proto__: null,
            __wbg_now_0a1b2c3d4e5f6071: function(arg0) { return arg0.now(); },
            __wbg_now_ffeeddccbbaa9988: function() { return Date.now(); },
        };
        const imports = { __proto__: null, "./app_bg.js": import0 };
        export function start() { wasm.start(); }
        function stop() { wasm.a_very_long_name_that_ends_here(0, 1); }
    "#;

    /// A function that calls another one.
    fn calls(program: &mut Module, other: FunctionId) -> FunctionId {
        let mut function = FunctionBuilder::new(&mut program.types, &[], &[]);
        function.func_body().call(other);
        function.finish(Vec::new(), &mut program.funcs)
    }

    fn program() -> Module {
        let mut program = Module::default();
        let kind = program.types.add(&[], &[]);
        let mut import = |name| program.add_import_func("./app_bg.js", name, kind).0;
        let one = import("__wbg_now_0a1b2c3d4e5f6071");
        let other = import("__wbg_now_ffeeddccbbaa9988");
        for (name, needs) in [
            ("start", one),
            ("a_very_long_name_that_ends_here", one),
            ("nobody_asks_for_this", other),
        ] {
            let function = calls(&mut program, needs);
            program.exports.add(name, function);
        }
        program
    }

    fn imports(program: &Module) -> Vec<(&str, &str)> {
        let imports = program.imports.iter();
        imports
            .map(|import| (import.module.as_str(), import.name.as_str()))
            .collect()
    }

    fn exports(program: &Module) -> Vec<&str> {
        let exports = program.exports.iter();
        exports.map(|export| export.name.as_str()).collect()
    }

    #[test]
    fn no_two_names_are_the_same() {
        let names: Vec<String> = (0..4000).map(short).collect();
        assert_eq!(
            [0, 1, 26, 51, 52, 53, 104].map(|number| names[number].as_str()),
            ["a", "b", "A", "Z", "aa", "ab", "ba"]
        );
        let different: HashSet<&String> = names.iter().collect();
        assert_eq!(different.len(), names.len());
    }

    #[test]
    fn both_sides_get_the_same_names() {
        let mut program = program();
        let script = shorten(SCRIPT, &mut program).expect("every name is there");
        assert_eq!(imports(&program), [("a", "a"), ("a", "b")]);
        assert_eq!(exports(&program), ["$a", "$b", "$c"]);
        for part in [
            "a: function(arg0) { return arg0.now(); }",
            "b: function() { return Date.now(); }",
            "{ __proto__: null, a: import0 }",
            // Only what comes from the program has a new name.
            "export function start() { wasm.$a(); }",
            "wasm.$b(0, 1); }\n",
        ] {
            assert!(script.contains(part), "{part} is not in {script}");
        }
    }

    #[test]
    fn a_name_that_the_script_does_not_have_is_a_mistake() {
        let without = SCRIPT.replace("__wbg_now_ffeeddccbbaa9988", "something_else");
        assert_eq!(
            shorten(&without, &mut program()),
            Err(Missing("__wbg_now_ffeeddccbbaa9988".to_owned()))
        );
        let without = SCRIPT.replace("./app_bg.js", "./other.js");
        assert!(shorten(&without, &mut program()).is_err());
    }

    #[test]
    fn what_nobody_asks_for_goes_with_all_that_it_needs() {
        let mut program = program();
        let script = shorten(SCRIPT, &mut program).expect("every name is there");
        drop_unused(&script, &mut program);
        assert_eq!(exports(&program), ["$a", "$b"]);
        assert_eq!(imports(&program), [("a", "a")]);
    }
}
